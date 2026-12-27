use crate::{
    features::{
        approvals::{self, Book},
        files, setup, size,
    },
    shared::{self, Config},
};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub fn init(root: &Path, codex: bool, confirmed: bool) -> Result<Value> {
    let registration = if codex {
        match setup::prepare(root, false, setup::Action::Register { confirmed })? {
            setup::Plan::Confirmation(preview) => return Ok(preview),
            plan => Some(plan),
        }
    } else {
        None
    };
    let _guard = approvals::lock(root)?;
    let dir = root.join(".sizecheck");
    let config = dir.join("config.toml");
    if !config.try_exists()? {
        fs::write(&config, shared::DEFAULT_CONFIG)
            .context("Cannot create .sizecheck/config.toml")?;
    }
    Config::load(root)?;
    if !dir.join("approvals.toml").try_exists()? {
        Book::default().save(root)?
    } else {
        Book::load(root)?;
    }
    let ignore = dir.join(".gitignore");
    let mut current = if ignore.try_exists()? {
        fs::read_to_string(&ignore).context("Cannot read .sizecheck/.gitignore")?
    } else {
        String::new()
    };
    if !current.lines().any(|line| line.trim() == "/local/") {
        if !current.is_empty() && !current.ends_with('\n') {
            current.push('\n')
        }
        current.push_str("/local/\n");
        fs::write(ignore, current).context("Cannot exclude .sizecheck/local from Git")?;
    }
    if let Some(plan) = registration {
        return plan.apply()
            .context("Project initialized, but Codex registration failed. Fix the issue and retry 'sizecheck setup codex'");
    }
    Ok(json!({"status":"ok","root":root,"initialized":true}))
}

pub fn doctor(root: &Path) -> Result<Value> {
    let mut issues = Vec::new();
    if !root.join(".sizecheck/config.toml").is_file() {
        issues.push("No project configuration. Run 'sizecheck init' to save approvals.".into());
    }
    let config = Config::load(root)
        .map_err(|e| issues.push(format!("{e:#}")))
        .ok();
    match Book::load(root) {
        Err(e) => issues.push(format!("{e:#}")),
        Ok(book) => {
            for path in book.files.keys() {
                match files::safe_path(root, path) {
                    Err(e) => issues.push(format!("Invalid exception '{path}': {e:#}")),
                    Ok(name) if !root.join(&name).is_file() => {
                        issues.push(format!("Missing file '{path}' has an exception."))
                    }
                    Ok(name) => {
                        if let Some(config) = &config
                            && (files::gitignored(root, &name)?
                                || size::plan(config, &name)?.is_none())
                        {
                            issues.push(format!("Ignored file '{path}' has an exception."));
                        }
                    }
                }
            }
        }
    }
    if let Some(config) = config {
        match files::collect(root, &files::Scope::Project) {
            Ok(selection) => {
                issues.extend(selection.errors);
                issues.extend(
                    config
                        .unmatched(&selection.paths)
                        .into_iter()
                        .map(|name| format!("Unmatched rule: {name}")),
                );
            }
            Err(e) => issues.push(format!("Cannot inspect project: {e:#}")),
        }
    }
    if let Err(e) = size::cache_health(root) {
        issues.push(format!("{e:#}"));
    }
    Ok(json!({"status":if issues.is_empty(){"ok"}else{"incomplete"},"issues":issues}))
}
