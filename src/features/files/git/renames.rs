use anyhow::{Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::Path,
};

#[cfg(any(windows, target_os = "macos"))]
use crate::shared::workspace::disk_spelling;
use crate::shared::workspace::{Source, Worktree};

use super::super::{IgnoreRules, is_link, safe_path};
use super::{
    batch::Blobs, changed_from, decode_path, fields, git, git_root, head, output, records,
    split_record,
};

pub type Rename = (String, String, String);

pub(super) struct HeadTree {
    pub(super) paths: BTreeSet<String>,
    pub(super) unique_blobs: Vec<(String, String)>,
}

impl HeadTree {
    pub(super) fn load(root: &Path, head: &str) -> Result<Self> {
        let tree = git(root, &["ls-tree", "-r", "-z", head, "--", "."])?;
        let mut paths = BTreeSet::new();
        let mut counts = HashMap::<&str, usize>::new();
        let mut blobs = Vec::new();
        for record in records(&tree) {
            let (header, bytes) = split_record(record)?;
            let (mode, kind, object) = fields(header)?;
            let regular = kind == "blob" && matches!(mode, "100644" | "100755");
            if regular {
                *counts.entry(object).or_default() += 1;
            }
            if let Ok(path) = decode_path(bytes) {
                paths.insert(path.clone());
                if regular {
                    blobs.push((path, object));
                }
            }
        }
        let unique_blobs = blobs
            .into_iter()
            .filter(|(_, object)| counts[object] == 1)
            .map(|(path, object)| (path, object.to_owned()))
            .collect();
        Ok(Self {
            paths,
            unique_blobs,
        })
    }
}

pub fn working_renames(root: &Path, eligible: impl Fn(&str) -> bool) -> Result<Vec<Rename>> {
    if git_root(root).is_none() {
        return Ok(Vec::new());
    }
    let Some(head) = head(root)? else {
        return Ok(Vec::new());
    };
    let tree = HeadTree::load(root, &head)?;
    let mut blobs = Blobs::new(root);
    let mut ignores = IgnoreRules::default();
    let mut sources = HashMap::new();
    let mut new_paths = BTreeSet::new();
    let worktree = Worktree::new(root);

    for (old, object) in tree.unique_blobs {
        if !eligible(&old)
            || safe_path(root, &old).is_err()
            || worktree.exists(&old)?
            || ignores.matches(root, &old)?
        {
            continue;
        }
        #[cfg(any(windows, target_os = "macos"))]
        if root.join(&old).try_exists()? {
            new_paths.insert(disk_spelling(root, &old)?);
        }
        let bytes = blobs
            .read(&object)
            .with_context(|| format!("Cannot read '{old}' from Git HEAD"))?;
        sources.insert(blake3::hash(&bytes), old);
    }
    if sources.is_empty() {
        return Ok(Vec::new());
    }
    let changed = changed_from(root, Some(&head))?;
    if !changed.errors.is_empty() {
        return Ok(Vec::new());
    }
    new_paths.extend(changed.paths);
    let mut matches = BTreeMap::<String, Vec<(String, String)>>::new();
    for new_path in new_paths {
        let Ok(new) = super::super::explicit_path(root, &new_path) else {
            continue;
        };
        if tree.paths.contains(&new) || ignores.matches(root, &new)? {
            continue;
        }
        let absolute = root.join(&new);
        if !absolute
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_file() && !is_link(&metadata))
        {
            continue;
        }
        let Ok(bytes) = fs::read(&absolute) else {
            // An unreadable new file could make the match ambiguous.
            return Ok(Vec::new());
        };
        let hash = blake3::hash(&bytes);
        let mut source = sources.get(&hash);
        if source.is_none() && bytes.windows(2).any(|pair| pair == b"\r\n") {
            let mut lf = blake3::Hasher::new();
            for line in bytes.split_inclusive(|&byte| byte == b'\n') {
                if let Some(content) = line.strip_suffix(b"\r\n") {
                    lf.update(content);
                    lf.update(b"\n");
                } else {
                    lf.update(line);
                }
            }
            if let Some(old) = sources.get(&lf.finalize())
                && git_normalizes_crlf(root, &new)?
            {
                source = Some(old);
            }
        }
        if let Some(old) = source {
            let record = matches.entry(old.clone()).or_default();
            if !record.iter().any(|(path, _)| path == &new) {
                record.push((new, hash.to_hex().to_string()));
            }
        }
    }
    Ok(matches
        .into_iter()
        .filter_map(|(old, mut destinations)| {
            if destinations.len() == 1 {
                destinations.pop().map(|(new, hash)| (old, new, hash))
            } else {
                None
            }
        })
        .collect())
}

// Only allow the checkout's line-ending conversion. Revalidation still uses the raw hash.
fn git_normalizes_crlf(root: &Path, path: &str) -> Result<bool> {
    let attrs = git(root, &["check-attr", "-z", "text", "eol", "--", path])?;
    let fields = records(&attrs).collect::<Vec<_>>();
    let [_, b"text", text, _, b"eol", eol] = fields.as_slice() else {
        return Ok(false);
    };
    if *text == b"unset" {
        return Ok(false);
    }
    if matches!(*text, b"set" | b"auto") || matches!(*eol, b"crlf" | b"lf") {
        return Ok(true);
    }
    let config = output(root, &["config", "--get", "core.autocrlf"])?;
    let value = String::from_utf8_lossy(&config.stdout);
    Ok(config.status.success()
        && matches!(value.trim().to_ascii_lowercase().as_str(), "true" | "input"))
}
