mod detect;
mod init;

pub(super) use init::init;

use crate::{
    features::{approvals::Book, files, size},
    shared::Config,
};
use anyhow::Result;
use serde_json::{Value, json};
use std::path::Path;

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
        match files::collect(root, &files::Scope::Project, &config) {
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
