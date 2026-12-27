mod check;
pub mod cli;
mod maintenance;
mod mcp;
mod review;

use crate::{
    features::{
        approvals::{self, Book},
        files, setup,
    },
    shared::Config,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub fn root(explicit: Option<PathBuf>) -> Result<PathBuf> {
    let path = if let Some(path) = explicit {
        path
    } else {
        let cwd = std::env::current_dir().context("Cannot locate the current directory")?;
        cwd.ancestors()
            .find(|dir| dir.join(".sizecheck/config.toml").is_file())
            .map(Path::to_owned)
            .or_else(|| files::git_root(&cwd))
            .unwrap_or(cwd)
    };
    ensure!(
        path.is_dir(),
        "Project root '{}' must be a directory.",
        path.display()
    );
    std::path::absolute(&path)
        .with_context(|| format!("Cannot resolve project root '{}'", path.display()))
}

fn check_storage(root: &Path) -> Result<()> {
    for name in [
        ".sizecheck",
        ".sizecheck/config.toml",
        ".sizecheck/approvals.toml",
        ".sizecheck/local",
        ".sizecheck/local/write.lock",
        ".sizecheck/local/cache.sqlite",
        ".sizecheck/.gitignore",
    ] {
        files::safe_path(root, name)?;
    }
    Ok(())
}

pub fn human(root: &Path) -> Result<bool> {
    check_storage(root)?;
    Ok(Config::load(root)?.human)
}

fn flag(args: &Value, key: &str) -> bool {
    args[key].as_bool().unwrap_or(false)
}

fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args[key]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .with_context(|| format!("Provide a nonempty '{key}'."))
}

pub fn invoke(root: &Path, tool: &str, args: Value, mcp: bool) -> Result<Value> {
    ensure!(
        !mcp || matches!(
            tool,
            "check" | "explain" | "approve" | "revoke" | "list_approvals" | "doctor"
        ),
        "Unknown MCP tool '{tool}'."
    );
    if matches!(tool, "setup" | "unsetup") {
        ensure!(
            required(&args, "client")? == "codex",
            "Only Codex setup is supported."
        );
        return setup::run(
            root,
            tool == "unsetup",
            flag(&args, "global"),
            flag(&args, "dry_run"),
            flag(&args, "confirmed"),
        );
    }
    check_storage(root)?;
    if tool == "init" {
        return maintenance::init(root, &args);
    }
    if tool == "doctor" {
        return maintenance::doctor(root);
    }
    let initialized = root.join(".sizecheck/config.toml").try_exists()?;
    let read_only = !initialized
        || flag(&args, "read_only")
        || args["scope"] == "staged"
        || matches!(tool, "explain" | "list_approvals");
    if matches!(tool, "approve" | "revoke" | "baseline") {
        ensure!(
            !read_only,
            "Run 'sizecheck init' before saving decisions in this project."
        );
    }
    let _guard = if read_only {
        None
    } else {
        Some(approvals::lock(root)?)
    };
    let before_files = if read_only {
        None
    } else {
        Some(project_files(root)?)
    };
    let config = Config::load(root)?;
    if mcp && config.human && matches!(tool, "approve" | "revoke") {
        bail!("Project requires human review. Use the CLI to manage approvals.")
    }
    let mut book = Book::load(root)?;
    for path in book.files.keys() {
        ensure!(
            files::safe_path(root, path)? == *path,
            "Invalid path '{path}' in approvals.toml."
        );
    }
    let before = book.clone();
    let result = match tool {
        "check" => check::run(root, &config, &mut book, &args, read_only, false)?,
        "baseline" => {
            if flag(&args, "replace") && !flag(&args, "confirmed") {
                return Ok(
                    json!({"status":"confirmation_required","message":"Replace all baseline entries with current sizes? Existing reviewed approvals will be preserved."}),
                );
            }
            ensure!(
                !book.baseline_created || flag(&args, "replace"),
                "Baseline already created. Use 'sizecheck baseline --replace' to request replacement."
            );
            check::run(
                root,
                &config,
                &mut book,
                &json!({"no_cache":true}),
                false,
                true,
            )?
        }
        "explain" => review::explain(root, &config, &book, required(&args, "path")?)?,
        "approve" => review::approve(root, &config, &mut book, &args, mcp)?,
        "revoke" => {
            let path = files::explicit_path(root, required(&args, "path")?)?;
            let removed = book.files.remove(&path).is_some();
            json!({"status":"ok","path":path,"revoked":removed})
        }
        "list_approvals" => review::list(root, &config, &book, &args)?,
        _ => bail!("Unknown operation '{tool}'."),
    };
    if !read_only && book != before && !(tool == "baseline" && result["status"] == "incomplete") {
        ensure!(
            Some(project_files(root)?) == before_files,
            "The project policy or approvals changed during the operation. Check the current branch and retry."
        );
        book.save(root)?;
    }
    Ok(result)
}

// Editors and Git do not participate in the project write lock.
fn project_files(root: &Path) -> Result<[Option<blake3::Hash>; 2]> {
    let fingerprint = |name: &str| -> Result<_> {
        let path = root.join(".sizecheck").join(name);
        match std::fs::read(&path) {
            Ok(data) => Ok(Some(blake3::hash(&data))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("Cannot read '{}'", path.display())),
        }
    };
    Ok([fingerprint("config.toml")?, fingerprint("approvals.toml")?])
}
