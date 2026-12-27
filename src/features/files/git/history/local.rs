use super::super::split_record;
use super::{POLICY_FILES, Tree, decode_path, excluded, git, records, safe_path};
use crate::shared::workspace::{Source, Stamp, Worktree, is_link};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

impl Tree {
    pub fn index(&self) -> Result<Self> {
        self.local_target(true)
    }

    pub fn worktree(&self) -> Result<Self> {
        // A worktree diff can show conflict markers as ordinary edits.
        let conflicts = git(&self.root, &["ls-files", "--unmerged", "-z", "--", "."])?;
        if let Some(record) = records(&conflicts).next() {
            let (_, path) = split_record(record)?;
            anyhow::bail!(
                "Resolve the Git conflict in '{}' before comparing.",
                decode_path(path)?
            );
        }
        self.local_target(false)
    }

    // Overlay Git's changes on the pinned base so policy-only edits also
    // re-evaluate unchanged files. The index supplies immutable blob IDs.
    fn local_target(&self, staged: bool) -> Result<Self> {
        let mut args = vec![
            "diff",
            "--raw",
            "-z",
            "--no-abbrev",
            "--no-color",
            "--relative",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--ita-invisible-in-index",
        ];
        if staged {
            args.push("--cached");
        }
        args.extend([&self.label, "--", "."]);
        let data = git(&self.root, &args)?;
        let mut changes = records(&data);
        let mut entries = self.entries.clone();
        let mut disk = BTreeSet::new();
        while let Some(header) = changes.next() {
            let path = decode_path(changes.next().context("Missing path in Git diff")?)?;
            let fields: Vec<_> = std::str::from_utf8(header)?.split_whitespace().collect();
            let &[_, mode, _, object, status] = fields.as_slice() else {
                anyhow::bail!("Unexpected Git diff record for '{path}'.");
            };
            ensure!(
                status != "U",
                "Resolve the Git conflict in '{path}' before comparing."
            );
            let regular = matches!(mode, "100644" | "100755");
            let policy = POLICY_FILES.contains(&path.as_str());
            if status != "D" {
                ensure!(path != ".sizecheck", "'.sizecheck' must be a directory.");
                for file in POLICY_FILES {
                    ensure!(
                        !Path::new(&path).starts_with(file) || (path == file && regular),
                        "'{file}' must be a regular file."
                    );
                }
            }
            if excluded(&path) && !policy {
                continue;
            }
            entries.remove(&path);
            if regular {
                // Git knows the normalized ID when the worktree matches the index.
                if !object.bytes().all(|byte| byte == b'0') {
                    entries.insert(path.clone(), object.into());
                }
                if !staged {
                    disk.insert(path);
                }
            }
        }
        if staged {
            return Self::new(&self.root, "staged".into(), entries, BTreeMap::new());
        }
        let others = git(
            &self.root,
            &[
                "ls-files",
                "--others",
                "--exclude-standard",
                "-z",
                "--",
                ".",
            ],
        )?;
        for raw in records(&others) {
            let path = decode_path(raw)?;
            if !excluded(&path) {
                disk.insert(path);
            }
        }
        // Local policy applies even if the project ignores .sizecheck in Git.
        for path in POLICY_FILES {
            safe_path(&self.root, path)?;
            if !entries.contains_key(path) && self.root.join(path).try_exists()? {
                disk.insert(path.into());
            }
        }
        let local = worktree_files(&self.root, disk)?;
        hash_files(&self.root, &local, &mut entries)?;
        Self::new(&self.root, "worktree".into(), entries, local)
    }
}

fn worktree_files(root: &Path, paths: BTreeSet<String>) -> Result<BTreeMap<String, Stamp>> {
    let source = Worktree::new(root);
    let mut files = BTreeMap::new();
    for path in paths {
        let metadata = root
            .join(&path)
            .symlink_metadata()
            .with_context(|| format!("Cannot inspect working tree file '{path}'"))?;
        if is_link(&metadata) || !metadata.is_file() {
            ensure!(
                !POLICY_FILES.contains(&path.as_str()),
                "'{path}' must be a regular file."
            );
            continue;
        }
        safe_path(root, &path)?;
        let stamp = source
            .stamp(&path)?
            .context("Missing working tree metadata")?;
        files.insert(path, stamp);
    }
    Ok(files)
}

// Use the repository's blob format for exact moves without writing objects
// or applying clean filters. Bound each command for Windows command lines.
fn hash_files(
    root: &Path,
    files: &BTreeMap<String, Stamp>,
    entries: &mut BTreeMap<String, String>,
) -> Result<()> {
    const COMMAND: [&str; 3] = ["hash-object", "--no-filters", "--"];
    let hash_batch = |args: &[&str], entries: &mut BTreeMap<String, String>| -> Result<()> {
        if args.len() == COMMAND.len() {
            return Ok(());
        }
        let output = String::from_utf8(git(root, args)?)?;
        let mut ids = output.lines();
        for path in &args[COMMAND.len()..] {
            let id = ids.next().context("Missing working tree blob ID")?;
            entries.insert((*path).into(), id.into());
        }
        ensure!(
            ids.next().is_none(),
            "Unexpected extra working tree blob ID"
        );
        Ok(())
    };
    let mut args = COMMAND.to_vec();
    let mut length = 0;
    for path in files.keys() {
        if entries.contains_key(path) {
            continue;
        }
        let cost = path.len() + 3;
        if length + cost > 24_000 {
            hash_batch(&args, entries)?;
            args.truncate(COMMAND.len());
            length = 0;
        }
        args.push(path);
        length += cost;
    }
    hash_batch(&args, entries)
}
