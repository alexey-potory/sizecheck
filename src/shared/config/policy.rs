use super::{Rule, validate_relative};
use crate::shared::workspace::extension;
use anyhow::{Context, Result, ensure};
use globset::{GlobBuilder, GlobMatcher};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Definition {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extends: Option<String>,
    pub defaults: Defaults,
    pub ignore: Ignore,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, u64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub files: BTreeMap<String, u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<GlobRule>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Defaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_lines: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warn_at_percent: Option<u32>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Ignore {
    patterns: Vec<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GlobRule {
    pattern: String,
    max_lines: u64,
}

struct Pattern {
    raw: String,
    matcher: GlobMatcher,
}

impl Pattern {
    fn new(raw: &str) -> Result<Self> {
        ensure!(!raw.is_empty(), "Glob pattern cannot be empty.");
        let matcher = GlobBuilder::new(raw)
            .literal_separator(true)
            .backslash_escape(true)
            .build()
            .with_context(|| format!("Invalid glob pattern '{raw}'"))?
            .compile_matcher();
        Ok(Self {
            raw: raw.into(),
            matcher,
        })
    }
}

pub(super) struct Policy {
    pub definition: Definition,
    ignores: Vec<Pattern>,
    rules: Vec<Pattern>,
}

impl Policy {
    pub fn compile(mut definition: Definition) -> Result<Self> {
        if let Some(percent) = definition.defaults.warn_at_percent {
            ensure!(
                (1..=100).contains(&percent),
                "warn_at_percent must be from 1 to 100."
            );
        }
        let mut extensions = BTreeMap::new();
        for (extension, limit) in definition.extensions {
            ensure!(
                !extension.is_empty()
                    && extension
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '+')),
                "Invalid extension '{extension}'. Use an extension without the leading dot."
            );
            ensure!(
                extensions
                    .insert(extension.to_ascii_lowercase(), limit)
                    .is_none(),
                "Duplicate extension '{extension}'. Extension rules ignore case."
            );
        }
        definition.extensions = extensions;
        for path in definition.files.keys() {
            validate_relative(path)?;
        }
        let ignores = definition
            .ignore
            .patterns
            .iter()
            .map(|p| Pattern::new(p))
            .collect::<Result<_>>()?;
        let rules = definition
            .rules
            .iter()
            .map(|r| Pattern::new(&r.pattern))
            .collect::<Result<_>>()?;
        Ok(Self {
            definition,
            ignores,
            rules,
        })
    }

    pub fn ignored(&self, path: &str) -> Option<&str> {
        self.ignores
            .iter()
            .find(|p| p.matcher.is_match(path))
            .map(|p| p.raw.as_str())
    }

    pub fn skips_directory(&self, path: &str) -> bool {
        self.ignores
            .iter()
            .any(|p| p.raw.ends_with("/**") && p.matcher.is_match(path))
    }

    pub fn override_rule(&self, path: &str, profile: Option<&str>) -> Option<Rule> {
        if let Some(&limit) = self.definition.files.get(path) {
            return Some(Rule::new(limit, "file", path, profile));
        }
        if let Some((pattern, rule)) = self
            .rules
            .iter()
            .zip(&self.definition.rules)
            .rev()
            .find(|(p, _)| p.matcher.is_match(path))
        {
            return Some(Rule::new(rule.max_lines, "glob", &pattern.raw, profile));
        }
        let ext = extension(path)?;
        let limit = self.definition.extensions.get(&ext)?;
        Some(Rule::new(*limit, "extension", &ext, profile))
    }

    pub fn unmatched(&self, paths: &[String]) -> Vec<String> {
        let mut unmatched: Vec<_> = self
            .ignores
            .iter()
            .chain(&self.rules)
            .filter(|pattern| !paths.iter().any(|path| pattern.matcher.is_match(path)))
            .map(|pattern| pattern.raw.clone())
            .collect();
        unmatched.extend(
            self.definition
                .files
                .keys()
                .filter(|path| !paths.contains(path))
                .cloned(),
        );
        unmatched.extend(
            self.definition
                .extensions
                .keys()
                .filter(|ext| {
                    !paths
                        .iter()
                        .any(|path| extension(path).as_ref() == Some(ext))
                })
                .map(|ext| format!("*.{ext}")),
        );
        unmatched
    }
}
