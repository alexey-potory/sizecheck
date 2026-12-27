use crate::shared::workspace::{Source, Stamp};
use anyhow::{Context, Result, ensure};
use ignore::gitignore::Gitignore;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
};

use super::super::{IgnoreRules, Selection, excluded, normalized, parse_gitignore};
use super::{
    batch::Blobs,
    decode_path, fields, git, head, name_list, records,
    renames::{HeadTree, Rename},
    split_record,
};

pub(in crate::features::files) struct Staged {
    root: PathBuf,
    head: Option<String>,
    entries: BTreeMap<String, IndexEntry>,
    selected: BTreeSet<String>,
    blobs: Blobs,
    complete: bool,
}

struct IndexEntry {
    object: String,
    regular: bool,
    conflicted: bool,
}

impl Source for Staged {
    fn stamp(&self, _path: &str) -> Result<Option<Stamp>> {
        Ok(None)
    }

    fn read(&mut self, path: &str, _expected: Option<Stamp>) -> Result<Vec<u8>> {
        let entry = self
            .entries
            .get(path)
            .filter(|_| self.selected.contains(path))
            .with_context(|| format!("'{path}' was not selected from the Git index"))?;
        self.blobs
            .read(&entry.object)
            .with_context(|| format!("Cannot read '{path}' from the Git index"))
    }

    fn exists(&self, path: &str) -> Result<bool> {
        let Some(entry) = self.entries.get(path) else {
            ensure!(
                self.complete,
                "Cannot establish whether '{path}' exists in an incomplete Git index snapshot"
            );
            return Ok(false);
        };
        ensure!(
            !entry.conflicted,
            "Cannot inspect '{path}' until its Git conflict is resolved"
        );
        Ok(true)
    }
}

impl Staged {
    pub(in crate::features::files) fn renames(&self) -> Result<Vec<Rename>> {
        let Some(head) = &self.head else {
            return Ok(Vec::new());
        };
        if !self.complete || self.selected.is_empty() {
            return Ok(Vec::new());
        }
        let tree = HeadTree::load(&self.root, head)?;
        let mut destinations = HashMap::<&str, Vec<&str>>::new();
        for path in &self.selected {
            if !tree.paths.contains(path) {
                destinations
                    .entry(&self.entries[path].object)
                    .or_default()
                    .push(path);
            }
        }
        let mut moves = Vec::new();
        if destinations.is_empty() {
            return Ok(moves);
        }
        let mut ignores = IgnoreRules::default();
        let mut blobs = Blobs::new(&self.root);
        for (old, object) in tree.unique_blobs {
            let Some(paths) = destinations.get(object.as_str()) else {
                continue;
            };
            let [new] = paths.as_slice() else {
                continue;
            };
            let directory = format!("{old}/");
            if self.entries.contains_key(&old)
                || self
                    .entries
                    .range(directory.clone()..)
                    .next()
                    .is_some_and(|(path, _)| path.starts_with(&directory))
                || ignores.matches_with(&self.root, &old, false, |dir| {
                    read_index_ignore(&self.root, dir, &self.entries, &mut blobs)
                })?
            {
                continue;
            }
            let bytes = blobs
                .read(&object)
                .with_context(|| format!("Cannot read staged rename of '{old}'"))?;
            moves.push((
                old,
                (*new).to_owned(),
                blake3::hash(&bytes).to_hex().to_string(),
            ));
        }
        Ok(moves)
    }
}

pub(in crate::features::files) fn staged(root: &Path) -> Result<Selection> {
    let head = head(root)?;
    let mut args = vec![
        "diff",
        "--cached",
        "--name-only",
        "-z",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--diff-filter=ACMTU",
        "--relative",
    ];
    args.extend(head.as_deref());
    args.extend(["--", "."]);
    let mut selection = Selection::default();
    name_list(&git(root, &args)?, &mut selection);
    let changed = std::mem::take(&mut selection.paths)
        .into_iter()
        .collect::<BTreeSet<_>>();
    let mut index = Staged {
        root: root.into(),
        head,
        entries: BTreeMap::new(),
        selected: BTreeSet::new(),
        blobs: Blobs::new(root),
        complete: true,
    };
    // A check with no staged paths needs no full index scan.
    if changed.is_empty() {
        index.complete = false;
        selection.index = Some(index);
        return Ok(selection);
    }
    let bytes = git(root, &["ls-files", "--stage", "-z", "--", "."])?;
    for record in records(&bytes) {
        let (header, bytes) = split_record(record)?;
        let Ok(path) = decode_path(bytes) else {
            // Invalid changed paths are already included in selection errors.
            index.complete = false;
            continue;
        };
        if excluded(&path) {
            continue;
        }
        let (mode, object, stage) = fields(header)?;
        index.entries.insert(
            path,
            IndexEntry {
                object: object.to_owned(),
                regular: matches!(mode, "100644" | "100755"),
                conflicted: stage != "0",
            },
        );
    }
    let mut ignores = IgnoreRules::default();
    for path in changed {
        if excluded(&path) {
            continue;
        }
        let Some(entry) = index.entries.get(&path) else {
            selection.errors.push(format!(
                "Cannot check '{path}' because the Git index changed. Run the check again."
            ));
            continue;
        };
        if entry.conflicted {
            selection.errors.push(format!(
                "Cannot check '{path}' until its Git conflict is resolved"
            ));
        } else if entry.regular {
            match ignores.matches_with(root, &path, false, |dir| {
                read_index_ignore(root, dir, &index.entries, &mut index.blobs)
            }) {
                Ok(false) => {
                    index.selected.insert(path);
                }
                Ok(true) => {}
                Err(error) => selection
                    .errors
                    .push(format!("Cannot check '{path}': {error:#}")),
            }
        }
    }
    index.complete &= selection.errors.is_empty();
    selection.paths.extend(index.selected.iter().cloned());
    selection.index = Some(index);
    Ok(selection)
}

fn read_index_ignore(
    root: &Path,
    directory: &Path,
    entries: &BTreeMap<String, IndexEntry>,
    blobs: &mut Blobs,
) -> Result<Option<Gitignore>> {
    let path = directory.join(".gitignore");
    let relative = normalized(path.strip_prefix(root)?)?;
    let Some(entry) = entries
        .get(&relative)
        .filter(|entry| entry.regular && !entry.conflicted)
    else {
        return Ok(None);
    };
    let bytes = blobs
        .read(&entry.object)
        .with_context(|| format!("Cannot read staged '{relative}'"))?;
    let text = std::str::from_utf8(&bytes)
        .with_context(|| format!("Staged '{relative}' is not valid UTF-8"))?;
    parse_gitignore(directory, &path, text).map(Some)
}
