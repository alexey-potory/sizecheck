mod policy;
mod profiles;

use anyhow::{Context, Result, ensure};
use policy::{Defaults, Definition, GlobRule, Ignore, Policy};
use profiles::{Profiles, Project};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, path::Path, sync::Arc};

pub const DEFAULT_CONFIG: &str = r#"version = 1

[defaults]
# max_lines = 300

[approval]
mode = "agent"

[ignore]
patterns = []
"#;

#[derive(Clone)]
pub struct Config {
    local: Arc<Policy>,
    profiles: Arc<Profiles>,
    pub human: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Rule {
    pub threshold: u64,
    pub source: String,
    pub pattern: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

impl Rule {
    fn new(threshold: u64, source: &str, pattern: &str, profile: Option<&str>) -> Self {
        Self {
            threshold,
            source: source.into(),
            pattern: pattern.into(),
            profile: profile.map(str::to_owned),
        }
    }
}

#[derive(Serialize)]
pub struct Exclusion<'a> {
    pub pattern: &'a str,
    pub profile: Option<&'a str>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    version: Option<u32>,
    profile: Option<String>,
    profiles: BTreeMap<String, Definition>,
    projects: Vec<Project>,
    defaults: Defaults,
    approval: Approval,
    ignore: Ignore,
    extensions: BTreeMap<String, u64>,
    files: BTreeMap<String, u64>,
    rules: Vec<GlobRule>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Approval {
    mode: ApprovalMode,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ApprovalMode {
    #[default]
    Agent,
    Human,
}

impl Config {
    pub fn load(root: &Path) -> Result<Self> {
        let path = root.join(".sizecheck/config.toml");
        let contents = match fs::read_to_string(&path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => DEFAULT_CONFIG.into(),
            Err(error) => {
                return Err(error).with_context(|| format!("Cannot read '{}'", path.display()));
            }
        };
        Self::parse(contents.trim_start_matches('\u{feff}'))
            .with_context(|| format!("Invalid configuration in '{}'", path.display()))
    }

    pub(crate) fn parse(text: &str) -> Result<Self> {
        let settings: Settings = toml::from_str(text)?;
        if let Some(version) = settings.version {
            ensure!(
                version == 1,
                "Unsupported configuration version {version}. Use configuration version 1."
            );
        }
        let local = Policy::compile(Definition {
            defaults: settings.defaults,
            ignore: settings.ignore,
            extensions: settings.extensions,
            files: settings.files,
            rules: settings.rules,
            extends: None,
        })?;
        let profiles = Profiles::new(settings.profile, settings.projects, settings.profiles)?;
        Ok(Self {
            human: matches!(settings.approval.mode, ApprovalMode::Human),
            local: Arc::new(local),
            profiles: Arc::new(profiles),
        })
    }

    pub fn root_profile(&self) -> Option<&str> {
        self.profiles.root()
    }

    pub fn profile(&self, path: &str) -> Option<&str> {
        self.profiles.active(path)
    }

    pub fn profiles(&self) -> serde_json::Value {
        self.profiles.describe(&self.local.definition)
    }

    pub fn warn_at_percent(&self, path: &str) -> Option<u32> {
        self.local.definition.defaults.warn_at_percent.or_else(|| {
            self.profiles
                .layers(path)
                .find_map(|(_, p, _)| p.definition.defaults.warn_at_percent)
        })
    }

    pub fn exclusion<'a>(&'a self, path: &'a str) -> Option<Exclusion<'a>> {
        if let Some(pattern) = self.local.ignored(path) {
            return Some(Exclusion {
                pattern,
                profile: None,
            });
        }
        if self.local.definition.files.contains_key(path) {
            return None;
        }
        self.profiles
            .layers(path)
            .find_map(|(name, policy, relative)| {
                policy.ignored(relative).map(|pattern| Exclusion {
                    pattern,
                    profile: Some(name),
                })
            })
    }

    // Only prune directories covered in full. An exact override or a nested
    // project may bring a descendant back into the check.
    pub fn skips_directory(&self, path: &str) -> bool {
        let prefix = format!("{path}/");
        self.profiles
            .layers(&prefix)
            .any(|(_, policy, relative)| policy.skips_directory(relative))
            && !self.profiles.nested_in(&prefix)
            && !self
                .local
                .definition
                .files
                .keys()
                .any(|file| file.starts_with(&prefix))
    }

    pub fn size_rule(&self, path: &str, eligible_by_default: bool) -> Result<Option<Rule>> {
        validate_relative(path)?;
        if path.split('/').any(|part| {
            part.eq_ignore_ascii_case(".git") || part.eq_ignore_ascii_case(".sizecheck")
        }) || self.exclusion(path).is_some()
        {
            return Ok(None);
        }
        if let Some(rule) = self.local.override_rule(path, None) {
            return Ok(Some(rule));
        }
        for (name, policy, relative) in self.profiles.layers(path) {
            if let Some(rule) = policy.override_rule(relative, Some(name)) {
                return Ok(Some(rule));
            }
        }
        if !eligible_by_default {
            return Ok(None);
        }
        if let Some(limit) = self.local.definition.defaults.max_lines {
            return Ok(Some(Rule::new(limit, "default", "", None)));
        }
        for (name, policy, _) in self.profiles.layers(path) {
            if let Some(limit) = policy.definition.defaults.max_lines {
                return Ok(Some(Rule::new(limit, "default", "", Some(name))));
            }
        }
        Ok(Some(Rule::new(300, "default", "", None)))
    }

    pub fn unmatched(&self, paths: &[String]) -> Vec<String> {
        self.local.unmatched(paths)
    }
}

fn validate_relative(path: &str) -> Result<()> {
    ensure!(
        !path.contains(['\\', ':', '\0'])
            && path
                .split('/')
                .all(|segment| !matches!(segment, "" | "." | "..")),
        "Invalid project-relative path '{path}'. Use '/' between path components."
    );
    Ok(())
}

#[cfg(test)]
mod tests;
