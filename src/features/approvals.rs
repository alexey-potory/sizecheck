mod decision;

use anyhow::{Context, Result, ensure};
pub use decision::{Change, FileReview, Finding, Mode, Outcome, SizeLimit, Warning};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::Path,
};
use tempfile::NamedTempFile;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub approved_lines: u64,
    pub ceiling: u64,
    pub threshold: u64,
    pub approved_by: String,
    pub approved_at: String,
    pub reason: String,
}

impl Entry {
    pub fn new(lines: u64, threshold: u64, origin: &str, reason: &str) -> Result<Self> {
        ensure!(!reason.trim().is_empty(), "An approval requires a reason.");
        ensure!(
            lines > threshold,
            "Only files over the threshold can be approved."
        );
        Ok(Self {
            approved_lines: lines,
            ceiling: lines,
            threshold,
            approved_by: origin.into(),
            approved_at: OffsetDateTime::now_utc().format(&Rfc3339)?,
            reason: reason.trim().into(),
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Book {
    version: u32,
    #[serde(default)]
    pub baseline_created: bool,
    #[serde(default)]
    pub files: BTreeMap<String, Entry>,
}
impl Default for Book {
    fn default() -> Self {
        Self {
            version: 1,
            baseline_created: false,
            files: BTreeMap::new(),
        }
    }
}

const STORE: &str = ".sizecheck/approvals.toml";

impl Book {
    pub fn load(root: &Path) -> Result<Self> {
        let path = root.join(STORE);
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let input = fs::read_to_string(&path)
            .with_context(|| format!("Cannot read '{}'", path.display()))?;
        Self::parse(&input)
    }

    pub fn parse(input: &str) -> Result<Self> {
        let book: Self = toml::from_str(input)
            .with_context(|| format!("Invalid '{STORE}'. Resolve any conflicts before retrying"))?;
        ensure!(
            book.version == 1,
            "Unsupported version {} in '{STORE}'.",
            book.version
        );
        for (name, item) in &book.files {
            ensure!(
                !name.is_empty() && crate::shared::workspace::normalized(Path::new(name))? == *name,
                "Invalid path '{name}' in '{STORE}'."
            );
            ensure!(
                item.threshold < item.ceiling
                    && item.ceiling <= item.approved_lines
                    && matches!(item.approved_by.as_str(), "agent" | "human" | "baseline")
                    && !item.approved_at.trim().is_empty()
                    && !item.reason.trim().is_empty(),
                "Invalid exception for '{name}' in '{STORE}'."
            );
        }
        Ok(book)
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        let path = root.join(STORE);
        let text = toml::to_string_pretty(self)?;
        let mut file = NamedTempFile::new_in(root.join(".sizecheck"))
            .context("Cannot create temporary approvals file")?;
        file.write_all(text.as_bytes())
            .context("Cannot write temporary approvals")?;
        file.as_file()
            .sync_all()
            .context("Cannot flush approvals")?;
        file.persist(path)
            .context("Cannot replace .sizecheck/approvals.toml")?;
        Ok(())
    }
}

// Serialize all CLI and MCP updates across reload, decision, and replacement.
pub fn lock(root: &Path) -> Result<File> {
    let dir = root.join(".sizecheck/local");
    fs::create_dir_all(&dir).context("Cannot create .sizecheck/local")?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("write.lock"))
        .context("Cannot open .sizecheck/local/write.lock")?;
    file.lock().context("Cannot lock project for updates")?;
    Ok(file)
}
