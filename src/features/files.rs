use crate::shared::Config;
mod git;
mod paths;

use crate::shared::workspace::{Source, Worktree, is_link, normalized};
use anyhow::{Context, Result};
use ignore::{
    WalkBuilder,
    gitignore::{Gitignore, GitignoreBuilder},
};
use std::{
    collections::HashMap,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

pub use git::{Tree, git_root, history, working_renames};
use paths::{excluded, relative_to};
pub use paths::{explicit_path, safe_path};

pub enum Scope {
    Project,
    Paths(Vec<String>),
    Changed,
    Staged,
}

#[derive(Default)]
pub struct Selection {
    pub paths: Vec<String>,
    pub errors: Vec<String>,
    pub worktree_head: Option<String>,
    index: Option<git::Staged>,
}

impl Selection {
    pub fn into_source(self, root: &Path) -> Box<dyn Source + '_> {
        match self.index {
            Some(index) => Box::new(index),
            None => Box::new(Worktree::new(root)),
        }
    }

    pub fn staged_renames(&self) -> Result<Vec<git::Rename>> {
        self.index
            .as_ref()
            .context("Selected scope has no Git index")?
            .renames()
    }
}

// Worktree measurements also support projects without Git or a first commit.
pub fn worktree_head(root: &Path) -> Option<String> {
    git::head(root).ok().flatten()
}

pub fn collect(root: &Path, scope: &Scope, config: &Config) -> Result<Selection> {
    let mut selection = Selection::default();
    let mut ignores = IgnoreRules::default();
    match scope {
        Scope::Project => {
            selection.worktree_head = worktree_head(root);
            walk(root, root, &mut selection, config);
        }
        Scope::Paths(paths) => {
            selection.worktree_head = worktree_head(root);
            for input in paths {
                if let Err(error) = collect_path(root, input, &mut ignores, &mut selection, config)
                {
                    selection.errors.push(format!("{error:#}"));
                }
            }
        }
        Scope::Staged => selection = git::staged(root)?,
        Scope::Changed => {
            selection.worktree_head = git::head(root)?;
            let candidates = git::changed_from(root, selection.worktree_head.as_deref())?;
            selection.errors = candidates.errors;
            for mut path in candidates.paths {
                let absolute = root.join(&path);
                match absolute.symlink_metadata() {
                    Ok(metadata) if metadata.is_file() && !is_link(&metadata) => {}
                    Ok(_) => continue,
                    Err(error) if error.kind() == ErrorKind::NotFound => continue,
                    Err(error) => {
                        selection
                            .errors
                            .push(format!("Cannot inspect '{path}': {error}"));
                        continue;
                    }
                }
                path = match explicit_path(root, &path) {
                    Ok(path) => path,
                    Err(error) => {
                        selection.errors.push(format!("{error:#}"));
                        continue;
                    }
                };
                match ignores.matches(root, &path) {
                    Ok(false) => selection.paths.push(path),
                    Ok(true) => {}
                    Err(error) => selection.errors.push(format!("{error:#}")),
                }
            }
        }
    }
    selection.paths.sort_unstable();
    selection.paths.dedup();
    Ok(selection)
}

pub fn gitignored(root: &Path, path: &str) -> Result<bool> {
    let path = safe_path(root, path)?;
    IgnoreRules::default().matches(root, &path)
}

#[derive(Default)]
struct IgnoreRules(HashMap<PathBuf, Option<Gitignore>>);

impl IgnoreRules {
    fn matches(&mut self, root: &Path, path: &str) -> Result<bool> {
        self.matches_with(root, path, root.join(path).is_dir(), read_gitignore)
    }

    fn matches_with(
        &mut self,
        root: &Path,
        path: &str,
        is_directory: bool,
        mut load: impl FnMut(&Path) -> Result<Option<Gitignore>>,
    ) -> Result<bool> {
        if excluded(path) {
            return Ok(true);
        }
        let mut current = root.to_path_buf();
        let mut ancestors = Vec::new();
        let mut parts = Path::new(path).components().peekable();
        while let Some(part) = parts.next() {
            if !self.0.contains_key(&current) {
                self.0.insert(current.clone(), load(&current)?);
            }
            ancestors.push(current.clone());
            current.push(part);
            let is_dir = parts.peek().is_some() || is_directory;
            if let Some(match_) = ancestors
                .iter()
                .rev()
                .filter_map(|ancestor| {
                    self.0[ancestor]
                        .as_ref()
                        .map(|rules| rules.matched(&current, is_dir))
                })
                .find(|entry| !entry.is_none())
                && match_.is_ignore()
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn read_gitignore(directory: &Path) -> Result<Option<Gitignore>> {
    let path = directory.join(".gitignore");
    match path.symlink_metadata() {
        Ok(metadata) if metadata.is_file() && !is_link(&metadata) => {}
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("Cannot inspect '{}'", path.display()));
        }
    }
    let text =
        fs::read_to_string(&path).with_context(|| format!("Cannot read '{}'", path.display()))?;
    parse_gitignore(directory, &path, &text).map(Some)
}

fn parse_gitignore(directory: &Path, path: &Path, text: &str) -> Result<Gitignore> {
    let mut builder = GitignoreBuilder::new(directory);
    for (number, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        builder
            .add_line(Some(path.to_owned()), line)
            .with_context(|| {
                format!(
                    "Invalid pattern in '{}' on line {}",
                    path.display(),
                    number + 1
                )
            })?;
    }
    builder
        .build()
        .with_context(|| format!("Cannot compile '{}'", path.display()))
}

fn collect_path(
    root: &Path,
    input: &str,
    ignores: &mut IgnoreRules,
    selection: &mut Selection,
    config: &Config,
) -> Result<()> {
    let path = explicit_path(root, input)?;
    if ignores.matches(root, &path)? {
        return Ok(());
    }
    let absolute = root.join(&path);
    let metadata = absolute
        .symlink_metadata()
        .with_context(|| format!("Cannot inspect '{input}'"))?;
    if metadata.is_dir() {
        walk(root, &absolute, selection, config);
    } else if metadata.is_file() {
        selection.paths.push(path);
    }
    Ok(())
}

fn walk(root: &Path, start: &Path, selection: &mut Selection, config: &Config) {
    let config = config.clone();
    let root_for_filter = root.to_path_buf();
    // Load ignore files from the project root down, even for an explicit subtree.
    let subtree = start.to_path_buf();
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(false)
        .ignore(false)
        .parents(false)
        .require_git(false);
    builder.git_global(false).git_exclude(false);
    builder.follow_links(false).filter_entry(move |entry| {
        if !entry.path().starts_with(&subtree) && !subtree.starts_with(entry.path()) {
            return false;
        }
        let excluded_path = entry
            .path()
            .strip_prefix(&root_for_filter)
            .ok()
            .and_then(Path::to_str)
            .is_some_and(|path| {
                #[cfg(windows)]
                let path = path.replace('\\', "/");
                excluded(path.as_ref())
                    || (entry.file_type().is_some_and(|kind| kind.is_dir())
                        && config.skips_directory(path.as_ref()))
            });
        !excluded_path && !entry.metadata().is_ok_and(|metadata| is_link(&metadata))
    });

    for entry in builder.build() {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                selection.errors.push(error.to_string());
                continue;
            }
        };
        if let Some(error) = entry.error() {
            selection.errors.push(error.to_string());
        }
        if entry.file_type().is_some_and(|kind| kind.is_file()) {
            match relative_to(root, entry.path()).and_then(normalized) {
                Ok(path) => selection.paths.push(path),
                Err(error) => selection.errors.push(format!("{error:#}")),
            }
        }
    }
}

#[cfg(test)]
mod tests;
