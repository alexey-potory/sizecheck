use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value as Json, json};
use std::{
    env, fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value};

const REGISTRATION: &str = "[mcp_servers.sizecheck]\ncommand = \"sizecheck\"\nargs = [\"serve\"]";

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Preview,
    Register { confirmed: bool },
    Remove,
}

pub enum Plan {
    Unchanged(Json),
    Confirmation(Json),
    Update {
        path: PathBuf,
        original: Option<String>,
        rendered: String,
        remove: bool,
    },
}

impl Plan {
    pub fn apply(self) -> Result<Json> {
        match self {
            Self::Unchanged(result) | Self::Confirmation(result) => Ok(result),
            Self::Update {
                path,
                original,
                rendered,
                remove,
            } => {
                save(&path, original.as_deref(), rendered.as_bytes())?;
                Ok(json!({
                    "status":"ok", "path":path, "changed":true,
                    "message": if remove { "Removed the sizecheck registration." } else { "Registered sizecheck with Codex." },
                }))
            }
        }
    }
}

pub fn prepare(root: &Path, global: bool, action: Action) -> Result<Plan> {
    let directory = if global {
        codex_home().context("Cannot locate the user configuration. Set CODEX_HOME")?
    } else {
        let directory = root.join(".codex");
        match directory.symlink_metadata() {
            Ok(metadata) => ensure!(
                metadata.is_dir() && !is_link(&metadata),
                "Cannot use '{}'. Expected a local Codex configuration directory",
                directory.display()
            ),
            Err(error) if error.kind() == ErrorKind::NotFound => (),
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("Cannot inspect '{}'", directory.display()));
            }
        }
        directory
    };
    edit(&directory.join("config.toml"), action)
}

fn codex_home() -> Option<PathBuf> {
    let env_path = |key| {
        env::var_os(key)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    env_path("CODEX_HOME").or_else(|| {
        let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        env_path(home).map(|path| path.join(".codex"))
    })
}

fn edit(path: &Path, action: Action) -> Result<Plan> {
    let remove = action == Action::Remove;
    let original = read_config(path)?;
    let before = original.as_deref().unwrap_or_default();
    let mut document = before.parse::<DocumentMut>().map_err(|error| {
        let position = error
            .span()
            .map(|span| format!(" near byte {}", span.start))
            .unwrap_or_default();
        anyhow::anyhow!(
            "Invalid TOML in '{}'{}. Correct the file and retry",
            path.display(),
            position
        )
    })?;
    let current = match document.get("mcp_servers") {
        Some(servers) => servers
            .as_table_like()
            .with_context(|| {
                format!(
                    "Expected 'mcp_servers' to be a table in '{}'",
                    path.display()
                )
            })?
            .get("sizecheck"),
        None => None,
    };

    if (remove && current.is_none()) || (!remove && current.is_some_and(is_registration)) {
        return Ok(Plan::Unchanged(json!({
            "status": "ok",
            "path": path,
            "changed": false,
            "message": if remove { "No sizecheck registration found." } else { "Sizecheck is already configured." },
        })));
    }

    let replace = !remove && current.is_some();
    let preview = if remove {
        "Remove [mcp_servers.sizecheck]".to_owned()
    } else {
        format!(
            "{}\n{REGISTRATION}",
            if replace {
                "Replace the existing sizecheck registration with"
            } else {
                "Add the sizecheck registration"
            }
        )
    };
    if action == Action::Preview {
        return Ok(Plan::Unchanged(json!({
            "status": "ok",
            "path": path,
            "changed": false,
            "dry_run": true,
            "requires_confirmation": replace,
            "preview": preview,
            "message": "Preview only.",
        })));
    }
    if original.is_some() {
        ensure_writable(path)?;
    }
    if replace && matches!(action, Action::Register { confirmed: false }) {
        return Ok(Plan::Confirmation(json!({
            "status": "confirmation_required",
            "path": path,
            "changed": false,
            "message": "The existing sizecheck registration differs. Confirm its replacement.",
            "preview": preview,
        })));
    }

    if remove {
        if let Some(servers) = document
            .get_mut("mcp_servers")
            .and_then(Item::as_table_like_mut)
        {
            servers.remove("sizecheck");
        }
    } else {
        insert(&mut document)?;
    }
    let mut rendered = document.to_string();
    if before.contains("\r\n") && !before.replace("\r\n", "").contains('\n') {
        rendered = rendered.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    Ok(Plan::Update {
        path: path.into(),
        original,
        rendered,
        remove,
    })
}

fn ensure_writable(path: &Path) -> Result<()> {
    let metadata =
        fs::metadata(path).with_context(|| format!("Cannot inspect '{}'", path.display()))?;
    ensure!(
        !metadata.permissions().readonly(),
        "Cannot edit '{}'. The configuration file is read-only.",
        path.display()
    );
    Ok(())
}

fn is_registration(item: &Item) -> bool {
    item.as_table_like().is_some_and(|table| {
        table.len() == 2
            && table.get("command").and_then(Item::as_str) == Some("sizecheck")
            && table
                .get("args")
                .and_then(Item::as_array)
                .is_some_and(|args| {
                    args.len() == 1 && args.get(0).and_then(Value::as_str) == Some("serve")
                })
    })
}

fn insert(document: &mut DocumentMut) -> Result<()> {
    let servers = document.entry("mcp_servers").or_insert_with(|| {
        let mut table = Table::new();
        table.set_implicit(true);
        Item::Table(table)
    });
    let args: Array = ["serve"].into_iter().collect();

    if let Some(servers) = servers.as_inline_table_mut() {
        let mut entry = InlineTable::new();
        entry.insert("command", Value::from("sizecheck"));
        entry.insert("args", Value::Array(args));
        servers.insert("sizecheck", Value::InlineTable(entry));
    } else {
        let servers = servers
            .as_table_mut()
            .context("Expected 'mcp_servers' to be a table")?;
        // Dotted keys are rendered inline by toml_edit even if a nested table is provided.
        let mut entry = Table::new();
        entry.insert("command", toml_edit::value("sizecheck"));
        entry.insert("args", Item::Value(Value::Array(args)));
        servers.insert("sizecheck", Item::Table(entry));
    }
    Ok(())
}

fn read_config(path: &Path) -> Result<Option<String>> {
    match path.symlink_metadata() {
        Ok(metadata) => ensure!(
            metadata.is_file() && !is_link(&metadata),
            "Cannot edit '{}'. Expected a regular configuration file",
            path.display()
        ),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("Cannot inspect '{}'", path.display()));
        }
    }
    fs::read_to_string(path)
        .map(Some)
        .with_context(|| format!("Cannot read '{}' as UTF-8", path.display()))
}

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    metadata.is_symlink()
}

fn save(path: &Path, original: Option<&str>, rendered: &[u8]) -> Result<()> {
    let directory = path
        .parent()
        .context("Codex configuration has no parent directory")?;
    fs::create_dir_all(directory)
        .with_context(|| format!("Cannot create '{}'", directory.display()))?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory).with_context(|| {
        format!(
            "Cannot prepare a configuration update in '{}'",
            directory.display()
        )
    })?;
    temporary
        .write_all(rendered)
        .with_context(|| format!("Cannot prepare '{}'", path.display()))?;
    if original.is_some() {
        let permissions = fs::metadata(path)
            .with_context(|| format!("Cannot inspect permissions for '{}'", path.display()))?
            .permissions();
        temporary
            .as_file()
            .set_permissions(permissions)
            .with_context(|| format!("Cannot preserve permissions for '{}'", path.display()))?;
    }
    temporary
        .as_file()
        .sync_all()
        .with_context(|| format!("Cannot save '{}'", path.display()))?;
    if read_config(path)?.as_deref() != original {
        bail!(
            "'{}' changed while sizecheck was preparing the update. Retry the command",
            path.display()
        );
    }
    let written = if original.is_some() {
        temporary.persist(path)
    } else {
        temporary.persist_noclobber(path)
    };
    written
        .map_err(|error| error.error)
        .with_context(|| format!("Cannot update '{}'", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests;
