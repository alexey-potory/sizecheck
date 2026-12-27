use std::{collections::BTreeMap, fs, io, path::Path};

use anyhow::{Context, Result, ensure};
use globset::{GlobBuilder, GlobMatcher};
use serde::{Deserialize, Serialize};

use super::counting::detect_language;

pub const DEFAULT_CONFIG: &str = r#"version = 1

[defaults]
max_lines = 300

[approval]
mode = "agent"

[ignore]
patterns = []
"#;

pub struct Config {
    settings: Settings,
    ignores: Vec<Pattern>,
    rules: Vec<Pattern>,
    pub human: bool,
    pub warn_at_percent: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Rule {
    pub threshold: u64,
    pub source: String,
    pub pattern: String,
}

impl Rule {
    fn new(threshold: u64, source: &str, pattern: &str) -> Self {
        Self {
            threshold,
            source: source.into(),
            pattern: pattern.into(),
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    version: u32,
    defaults: Defaults,
    approval: Approval,
    ignore: Ignore,
    extensions: BTreeMap<String, u64>,
    files: BTreeMap<String, u64>,
    rules: Vec<GlobRule>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 1,
            defaults: Defaults::default(),
            approval: Approval::default(),
            ignore: Ignore::default(),
            extensions: BTreeMap::new(),
            files: BTreeMap::new(),
            rules: Vec::new(),
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Defaults {
    max_lines: u64,
    warn_at_percent: Option<u32>,
}

impl Default for Defaults {
    fn default() -> Self {
        Self {
            max_lines: 300,
            warn_at_percent: None,
        }
    }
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

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Ignore {
    patterns: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GlobRule {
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

    fn parse(text: &str) -> Result<Self> {
        let mut settings: Settings = toml::from_str(text)?;
        ensure!(
            settings.version == 1,
            "Unsupported configuration version {}. Use configuration version 1.",
            settings.version
        );
        if let Some(percent) = settings.defaults.warn_at_percent {
            ensure!(
                (1..=100).contains(&percent),
                "warn_at_percent must be from 1 to 100."
            );
        }
        let mut extensions = BTreeMap::new();
        for (extension, limit) in &settings.extensions {
            ensure!(
                !extension.is_empty()
                    && extension
                        .chars()
                        .all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '+'),
                "Invalid extension '{extension}'. Use an extension without the leading dot."
            );
            ensure!(
                extensions
                    .insert(extension.to_ascii_lowercase(), *limit)
                    .is_none(),
                "Duplicate extension '{extension}'. Extension rules ignore case."
            );
        }
        settings.extensions = extensions;
        for path in settings.files.keys() {
            validate_relative(path)?;
        }
        let ignores = settings
            .ignore
            .patterns
            .iter()
            .map(|p| Pattern::new(p))
            .collect::<Result<_>>()?;
        let rules = settings
            .rules
            .iter()
            .map(|r| Pattern::new(&r.pattern))
            .collect::<Result<_>>()?;
        Ok(Self {
            human: matches!(settings.approval.mode, ApprovalMode::Human),
            warn_at_percent: settings.defaults.warn_at_percent,
            ignores,
            rules,
            settings,
        })
    }

    pub fn rule(&self, path: &str) -> Result<Option<Rule>> {
        validate_relative(path)?;
        if path.split('/').any(|part| {
            part.eq_ignore_ascii_case(".git") || part.eq_ignore_ascii_case(".sizecheck")
        }) || self
            .ignores
            .iter()
            .any(|pattern| pattern.matcher.is_match(path))
        {
            return Ok(None);
        }
        if let Some(&limit) = self.settings.files.get(path) {
            return Ok(Some(Rule::new(limit, "file", path)));
        }
        if let Some((pattern, rule)) = self
            .rules
            .iter()
            .zip(&self.settings.rules)
            .rev()
            .find(|(pattern, _)| pattern.matcher.is_match(path))
        {
            return Ok(Some(Rule::new(rule.max_lines, "glob", &pattern.raw)));
        }
        if let Some(ext) = extension(path)
            && let Some(&limit) = self.settings.extensions.get(&ext)
        {
            return Ok(Some(Rule::new(limit, "extension", &ext)));
        }
        if documentation(path) || detect_language(path).is_none() {
            return Ok(None);
        }
        Ok(Some(Rule::new(
            self.settings.defaults.max_lines,
            "default",
            "",
        )))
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
            self.settings
                .files
                .keys()
                .filter(|path| !paths.contains(path))
                .cloned(),
        );
        unmatched.extend(
            self.settings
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

pub(super) fn extension(path: &str) -> Option<String> {
    Path::new(path)
        .extension()?
        .to_str()
        .map(str::to_ascii_lowercase)
}

fn documentation(path: &str) -> bool {
    if path.rsplit_once('/').is_some_and(|(directory, _)| {
        directory.split('/').any(|part| {
            part.eq_ignore_ascii_case("docs") || part.eq_ignore_ascii_case("documentation")
        })
    }) {
        return true;
    }
    let cmake_file = path
        .rsplit('/')
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case("CMakeLists.txt"));
    !cmake_file
        && matches!(
            extension(path).as_deref(),
            Some(
                "md" | "markdown"
                    | "mdx"
                    | "rst"
                    | "adoc"
                    | "asciidoc"
                    | "txt"
                    | "tex"
                    | "org"
                    | "rtf"
            )
        )
}

#[cfg(test)]
mod tests;
