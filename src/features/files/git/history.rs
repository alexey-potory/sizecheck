use crate::shared::workspace::{Source, Stamp};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use super::super::{IgnoreRules, excluded, parse_gitignore};
use super::{
    batch::Blobs, decode_path, fields, historical_command, records, run, split_record, stdout,
};

pub struct Tree {
    pub commit: String,
    root: PathBuf,
    entries: BTreeMap<String, String>,
    ignores: IgnoreRules,
    blobs: Blobs,
}

impl Tree {
    pub fn entries(&self) -> &BTreeMap<String, String> {
        &self.entries
    }

    pub fn ignored(&mut self, path: &str) -> Result<bool> {
        self.ignores
            .matches_with(&self.root, path, false, |_| Ok(None))
    }

    fn load(root: &Path, commit: String) -> Result<Self> {
        let bytes = git(root, &["ls-tree", "-r", "-t", "-z", &commit, "--", "."])?;
        let mut entries = BTreeMap::new();
        for record in records(&bytes) {
            let (header, bytes) = split_record(record)?;
            let (mode, kind, object) = fields(header)?;
            // With -t Git lists the project root and its ancestors as ./, ../, ../../, etc.
            if kind == "tree" && bytes.ends_with(b"/") {
                continue;
            }
            let path =
                decode_path(bytes).with_context(|| format!("Invalid path in Git tree {commit}"))?;
            ensure!(
                path.as_bytes() == bytes,
                "Noncanonical path '{path}' in Git tree {commit}"
            );
            let regular = kind == "blob" && matches!(mode, "100644" | "100755");
            let policy = matches!(
                path.as_str(),
                ".sizecheck/config.toml" | ".sizecheck/approvals.toml"
            );
            if path == ".sizecheck" {
                ensure!(
                    kind == "tree",
                    "'.sizecheck' in Git tree {commit} must be a directory"
                );
            } else if policy {
                ensure!(
                    regular,
                    "'{path}' in Git tree {commit} must be a regular file"
                );
            }
            if regular && (policy || !excluded(&path)) {
                ensure!(
                    entries.insert(path.clone(), object.to_owned()).is_none(),
                    "Duplicate path '{path}' in Git tree {commit}"
                );
            }
        }
        let mut blobs = Blobs::historical(root);
        let mut ignores = IgnoreRules::default();
        for (path, object) in &entries {
            if path.rsplit('/').next() != Some(".gitignore") {
                continue;
            }
            let absolute = root.join(path);
            let directory = absolute.parent().context("Git ignore file has no parent")?;
            let bytes = blobs
                .read(object)
                .with_context(|| format!("Cannot read '{path}' at Git commit {commit}"))?;
            let text = std::str::from_utf8(&bytes)
                .with_context(|| format!("'{path}' at Git commit {commit} is not valid UTF-8"))?;
            let rules = parse_gitignore(directory, &absolute, text)
                .with_context(|| format!("Cannot load '{path}' at Git commit {commit}"))?;
            ignores.0.insert(directory.to_owned(), Some(rules));
        }
        Ok(Self {
            commit,
            root: root.into(),
            entries,
            ignores,
            blobs,
        })
    }
}

impl Source for Tree {
    fn stamp(&self, _path: &str) -> Result<Option<Stamp>> {
        Ok(None)
    }

    fn read(&mut self, path: &str, _expected: Option<Stamp>) -> Result<Vec<u8>> {
        let object = self.entries.get(path).with_context(|| {
            format!(
                "'{path}' is not a regular file at Git commit {}",
                self.commit
            )
        })?;
        self.blobs
            .read(object)
            .with_context(|| format!("Cannot read '{path}' at Git commit {}", self.commit))
    }

    fn exists(&self, path: &str) -> Result<bool> {
        Ok(self.entries.contains_key(path))
    }
}

pub fn history(root: &Path, base: &str, target: &str) -> Result<(String, Tree, Tree)> {
    let base = resolve(root, base).context("Cannot resolve base revision")?;
    let target = resolve(root, target).context("Cannot resolve target revision")?;
    let args = ["merge-base", "--all", &base, &target];
    let result = run(root, historical_command(root), &args)?;
    if result.status.code() == Some(1) {
        bail!(
            "Git commits {base} and {target} have no merge base. Check that the histories are related and fetch any missing history."
        );
    }
    let merge_bases = String::from_utf8(stdout(root, &args, result)?)?;
    let mut commits = merge_bases.lines();
    let merge_base = commits.next().context("Git returned no merge base")?;
    ensure!(
        commits.next().is_none(),
        "Git commits {base} and {target} have multiple merge bases. Choose a specific base commit."
    );
    Ok((
        base,
        Tree::load(root, merge_base.to_owned())?,
        Tree::load(root, target)?,
    ))
}

fn resolve(root: &Path, revision: &str) -> Result<String> {
    ensure!(
        !revision.trim().is_empty() && !revision.starts_with('-'),
        "Invalid Git revision '{revision}'"
    );
    let args = [
        "rev-parse",
        "--verify",
        "--end-of-options",
        &format!("{revision}^{{commit}}"),
    ];
    let bytes = git(root, &args)
        .with_context(|| format!("Cannot resolve '{revision}' to a Git commit. Verify the reference and available history."))?;
    Ok(String::from_utf8(bytes)?.trim().to_owned())
}

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    stdout(root, args, run(root, historical_command(root), args)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn commit(root: &Path) {
        git(root, &["add", "-f", "--", "."]).unwrap();
        git(
            root,
            &[
                "-c",
                "user.name=Sizecheck Test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                "Test snapshot",
            ],
        )
        .unwrap();
    }

    #[test]
    fn subtree_snapshot_uses_project_relative_paths_and_committed_ignores() {
        let repo = tempfile::tempdir().unwrap();
        git(repo.path(), &["init", "-q"]).unwrap();
        git(repo.path(), &["config", "core.autocrlf", "false"]).unwrap();
        fs::write(repo.path().join(".gitignore"), "inside/\n").unwrap();
        fs::write(repo.path().join("outside.rs"), "outside\n").unwrap();
        commit(repo.path());
        let root = repo.path().join("inside/apps/web");
        fs::create_dir_all(root.join(".sizecheck")).unwrap();
        fs::write(root.join(".sizecheck/config.toml"), "").unwrap();
        fs::write(root.join(".gitignore"), "ignored.rs\n").unwrap();
        fs::write(root.join("file.rs"), "committed\n").unwrap();
        commit(repo.path());

        fs::write(root.join("file.rs"), "worktree\n").unwrap();
        fs::write(root.join(".gitignore"), "file.rs\n").unwrap();
        let (_, before, mut snapshot) = history(&root, "HEAD~1", "HEAD").unwrap();
        assert!(before.entries().is_empty());
        assert_eq!(
            snapshot
                .entries()
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            [".gitignore", ".sizecheck/config.toml", "file.rs"]
        );
        assert!(snapshot.ignored("ignored.rs").unwrap());
        assert!(!snapshot.ignored("file.rs").unwrap());
        assert_eq!(snapshot.read("file.rs", None).unwrap(), b"committed\n");
    }

    #[test]
    fn snapshot_rejects_malformed_ignore_without_other_files_in_directory() {
        let repo = tempfile::tempdir().unwrap();
        git(repo.path(), &["init", "-q"]).unwrap();
        fs::create_dir(repo.path().join("empty")).unwrap();
        fs::write(repo.path().join("empty/.gitignore"), "{\n").unwrap();
        commit(repo.path());

        let error = history(repo.path(), "HEAD", "HEAD").err().unwrap();
        assert!(format!("{error:#}").contains("Invalid pattern"));
    }
}
