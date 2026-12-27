use anyhow::{Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    io::ErrorKind,
    path::Path,
};

use super::super::{IgnoreRules, excluded, is_link, safe_path, unique};
use super::{changed, decode_path, fields, git, git_root, has_head, records, split_record};

pub fn renames(root: &Path) -> Result<Vec<(String, String, String)>> {
    if git_root(root).is_none() || !has_head(root)? {
        return Ok(Vec::new());
    }
    let tree = git(root, &["ls-tree", "-r", "-z", "HEAD", "--", "."])?;
    let mut head_paths = BTreeSet::new();
    let mut source_counts = HashMap::<&str, usize>::new();
    let mut deleted = BTreeMap::new();

    for record in records(&tree) {
        let (header, bytes) = split_record(record)?;
        let (mode, kind, object) = fields(header)?;
        if kind != "blob" || !matches!(mode, "100644" | "100755") {
            continue;
        }
        *source_counts.entry(object).or_default() += 1;
        let Ok(path) = decode_path(bytes) else {
            continue;
        };
        if !excluded(&path)
            && let Err(error) = root.join(&path).symlink_metadata()
            && error.kind() == ErrorKind::NotFound
            && safe_path(root, &path).is_ok()
        {
            deleted.insert(path.clone(), object);
        }
        head_paths.insert(path);
    }
    if deleted.is_empty() {
        return Ok(Vec::new());
    }

    let mut sources = HashMap::new();
    for (path, object) in deleted {
        if source_counts[object] == 1 {
            let bytes = git(root, &["cat-file", "blob", object])
                .with_context(|| format!("Cannot read '{path}' from Git HEAD"))?;
            sources.insert(blake3::hash(&bytes), path);
        }
    }
    if sources.is_empty() {
        return Ok(Vec::new());
    }

    let mut matches = BTreeMap::<String, Vec<(String, String)>>::new();
    let mut ignores = IgnoreRules::default();
    let candidates = changed(root)?;
    if !candidates.errors.is_empty() {
        return Ok(Vec::new());
    }
    for new_path in unique(candidates.paths) {
        if head_paths.contains(&new_path)
            || safe_path(root, &new_path).is_err()
            || ignores.matches(root, &new_path)?
        {
            continue;
        }
        let absolute = root.join(&new_path);
        if !absolute
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_file() && !is_link(&metadata))
        {
            continue;
        }
        let Ok(bytes) = fs::read(&absolute) else {
            // An unreadable new file could be another match. Keep all exceptions in place.
            return Ok(Vec::new());
        };
        let hash = blake3::hash(&bytes);
        if let Some(old_path) = sources.get(&hash) {
            matches
                .entry(old_path.clone())
                .or_default()
                .push((new_path, hash.to_hex().to_string()));
        }
    }
    Ok(matches
        .into_iter()
        .filter_map(|(old_path, mut new_paths)| {
            if new_paths.len() == 1 {
                new_paths
                    .pop()
                    .map(|(new_path, hash)| (old_path, new_path, hash))
            } else {
                None
            }
        })
        .collect())
}
