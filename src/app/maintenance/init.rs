use crate::{
    features::{
        approvals::{self, Book},
        setup,
    },
    shared::{Config, DEFAULT_CONFIG, config_file},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path};
use toml_edit::{DocumentMut, Item, value};

use super::detect;

pub(in crate::app) fn init(
    root: &Path,
    codex: bool,
    confirmed: bool,
    profile: Option<&str>,
) -> Result<Value> {
    let registration = if codex {
        match setup::prepare(root, false, setup::Action::Register { confirmed })? {
            setup::Plan::Confirmation(preview) => return Ok(preview),
            plan => Some(plan),
        }
    } else {
        None
    };
    let dir = root.join(".sizecheck");
    let path = dir.join("config.toml");
    let original = config_file::read(&path)?;
    let selected = match profile {
        None if original.is_none() => detect::profile(root)?,
        explicit => explicit,
    };
    let before = original.as_deref().unwrap_or(DEFAULT_CONFIG);
    let updated = selected
        .map(|name| select_profile(&path, before, name))
        .transpose()?;
    let rendered = updated.as_deref().unwrap_or(before);
    let config = Config::parse(rendered.trim_start_matches('\u{feff}'))
        .with_context(|| format!("Invalid configuration in '{}'", path.display()))?;
    let _guard = approvals::lock(root)?;
    ensure!(
        config_file::read(&path)? == original,
        "Project configuration changed during initialization. Run 'sizecheck init' again."
    );
    let has_approvals = dir.join("approvals.toml").try_exists()?;
    if has_approvals {
        Book::load(root)?;
    }
    if original.as_deref() != Some(rendered) {
        config_file::save(&path, original.as_deref(), rendered)?;
    }
    if !has_approvals {
        Book::default().save(root)?;
    }

    let ignore = dir.join(".gitignore");
    let mut current = if ignore.try_exists()? {
        fs::read_to_string(&ignore).context("Cannot read .sizecheck/.gitignore")?
    } else {
        String::new()
    };
    if !current.lines().any(|line| line.trim() == "/local/") {
        if !current.is_empty() && !current.ends_with('\n') {
            current.push('\n');
        }
        current.push_str("/local/\n");
        fs::write(ignore, current).context("Cannot exclude .sizecheck/local from Git")?;
    }
    let mut result = match registration {
        Some(plan) => plan.apply()
            .context("Project initialized, but Codex registration failed. Fix the issue and retry 'sizecheck setup codex'")?,
        None => json!({"status":"ok","root":root,"initialized":true}),
    };
    result["profile"] = json!(config.root_profile());
    Ok(result)
}

fn select_profile(path: &Path, original: &str, profile: &str) -> Result<String> {
    let input = original.strip_prefix('\u{feff}').unwrap_or(original);
    let mut document = input.parse::<DocumentMut>().with_context(|| {
        format!(
            "Invalid TOML in '{}'. Correct the file and retry",
            path.display()
        )
    })?;
    let existing = document.get("profile");
    ensure!(
        existing.is_none_or(|item| item.as_str().is_some()),
        "Expected a string for 'profile' in '{}'. Correct the configuration and retry.",
        path.display()
    );
    if (profile == "none" && existing.is_none())
        || existing.and_then(Item::as_str) == Some(profile) && profile != "none"
    {
        return Ok(original.to_owned());
    }
    if profile == "none" {
        document.remove("profile");
    } else if let Some(current) = document.get_mut("profile").and_then(Item::as_value_mut) {
        let mut replacement = toml_edit::Value::from(profile);
        *replacement.decor_mut() = current.decor().clone();
        *current = replacement;
    } else {
        document.insert("profile", value(profile));
    }
    let mut rendered = document.to_string();
    if original.starts_with('\u{feff}') {
        rendered.insert(0, '\u{feff}');
    }
    Ok(rendered)
}
