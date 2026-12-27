use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::{File, Metadata},
    io::{ErrorKind, Read},
    path::{Component, Path},
    time::UNIX_EPOCH,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    pub modified: Option<i64>,
}

/// Read project state using normalized paths supplied by file selection.
pub trait Source {
    /// Return the worktree metadata used to check cache freshness. Git blobs
    /// are pinned by object ID and have no worktree metadata.
    fn stamp(&self, path: &str) -> Result<Option<Stamp>>;
    /// Read a selected file and verify any previously observed metadata.
    fn read(&mut self, path: &str, expected: Option<Stamp>) -> Result<Vec<u8>>;
    /// Check exact path membership, including paths outside the selection.
    fn exists(&self, path: &str) -> Result<bool>;
}

pub struct Worktree<'a> {
    root: &'a Path,
}

impl<'a> Worktree<'a> {
    pub fn new(root: &'a Path) -> Self {
        Self { root }
    }
}

impl Source for Worktree<'_> {
    fn stamp(&self, path: &str) -> Result<Option<Stamp>> {
        inspect(&self.root.join(path)).map(Some)
    }

    fn read(&mut self, path: &str, expected: Option<Stamp>) -> Result<Vec<u8>> {
        let absolute = self.root.join(path);
        let before = match expected {
            Some(stamp) => stamp,
            None => inspect(&absolute)?,
        };
        let mut file = File::open(&absolute)
            .with_context(|| format!("Cannot open '{}'", absolute.display()))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .with_context(|| format!("Cannot read '{}'", absolute.display()))?;
        let after = inspect(&absolute)?;
        ensure!(
            before == after && before.size == bytes.len() as u64,
            "'{}' changed while it was read. Run the check again.",
            absolute.display()
        );
        Ok(bytes)
    }

    fn exists(&self, path: &str) -> Result<bool> {
        let absolute = self.root.join(path);
        match absolute.symlink_metadata() {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error).with_context(|| format!("Cannot inspect '{path}'")),
            #[cfg(any(windows, target_os = "macos"))]
            Ok(metadata) if !is_link(&metadata) => Ok(disk_spelling(self.root, path)? == path),
            Ok(_) => Ok(true),
        }
    }
}

fn inspect(path: &Path) -> Result<Stamp> {
    let metadata = path
        .symlink_metadata()
        .with_context(|| format!("Cannot inspect '{}'", path.display()))?;
    ensure!(
        metadata.is_file() && !is_link(&metadata),
        "'{}' is not a regular file.",
        path.display()
    );
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .and_then(|time| i64::try_from(time.as_nanos()).ok());
    Ok(Stamp {
        size: metadata.len(),
        modified,
    })
}

#[cfg(any(windows, target_os = "macos"))]
pub fn disk_spelling(root: &Path, path: &str) -> Result<String> {
    let absolute = std::fs::canonicalize(root.join(path))?;
    let base = std::fs::canonicalize(root)?;
    normalized(
        absolute
            .strip_prefix(base)
            .context("Selected path is outside the project")?,
    )
}

pub fn extension(path: &str) -> Option<String> {
    Path::new(path)
        .extension()?
        .to_str()
        .map(str::to_ascii_lowercase)
}

pub fn normalized(path: &Path) -> Result<String> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => {
                let part = part
                    .to_str()
                    .with_context(|| format!("Path '{}' is not valid UTF-8", path.display()))?;
                #[cfg(windows)]
                ensure!(
                    !part.contains(':') && !part.ends_with(['.', ' ']),
                    "Path '{}' contains an unsupported Windows file name",
                    path.display()
                );
                parts.push(part);
            }
            _ => bail!("Path '{}' must stay within the project", path.display()),
        }
    }
    Ok(parts.join("/"))
}

pub fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // A junction is a reparse point even when it is not reported as a symbolic link.
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    metadata.is_symlink()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn worktree_read_detects_a_change_after_inspecting_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.rs");
        fs::write(&path, "original").unwrap();
        let mut worktree = Worktree::new(dir.path());
        let stamp = worktree.stamp("a.rs").unwrap();
        fs::write(&path, "changed length").unwrap();
        assert!(worktree.read("a.rs", stamp).is_err());
        assert_eq!(worktree.read("a.rs", None).unwrap(), b"changed length");
    }
}
