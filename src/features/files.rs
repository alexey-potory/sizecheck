mod git;

use anyhow::{Context, Result, bail, ensure};
use ignore::{
    WalkBuilder,
    gitignore::{Gitignore, GitignoreBuilder},
};
use std::{
    collections::{BTreeSet, HashMap},
    fs::{self, Metadata},
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};

pub use git::{git_root, renames, staged_bytes};

#[derive(Default)]
pub struct Selection {
    pub paths: Vec<String>,
    pub errors: Vec<String>,
}

pub fn collect(root: &Path, scope: &str, paths: &[String]) -> Result<Selection> {
    let mut selection = Selection::default();
    let mut ignores = IgnoreRules::default();
    match scope {
        "project" => walk(root, root, &mut selection),
        "paths" => {
            for input in paths {
                if let Err(error) = collect_path(root, input, &mut ignores, &mut selection) {
                    selection.errors.push(format!("{error:#}"));
                }
            }
        }
        "staged" => selection = git::staged(root)?,
        "changed" => {
            let candidates = git::changed(root)?;
            selection.errors = candidates.errors;
            for path in candidates.paths {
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
                if let Err(error) = safe_path(root, &path) {
                    selection.errors.push(format!("{error:#}"));
                    continue;
                }
                match ignores.matches(root, &path) {
                    Ok(false) => selection.paths.push(path),
                    Ok(true) => {}
                    Err(error) => selection.errors.push(format!("{error:#}")),
                }
            }
        }
        _ => bail!("Unknown check scope '{scope}'."),
    }
    selection.paths.sort_unstable();
    selection.paths.dedup();
    Ok(selection)
}

pub fn safe_path(root: &Path, input: &str) -> Result<String> {
    let path = Path::new(input);
    let relative = if path.is_absolute() {
        relative_to(root, path).with_context(|| format!("Path '{input}' is outside the project"))?
    } else {
        path
    };
    let relative = normalized(relative)?;
    let mut current = root.to_path_buf();
    for part in Path::new(&relative).components() {
        current.push(part);
        match current.symlink_metadata() {
            Ok(metadata) => ensure!(
                !is_link(&metadata),
                "Path '{input}' contains a symbolic link or reparse point"
            ),
            Err(error) if error.kind() == ErrorKind::NotFound => break,
            Err(error) => return Err(error).with_context(|| format!("Cannot inspect '{input}'")),
        }
    }
    Ok(relative)
}

pub fn explicit_path(root: &Path, input: &str) -> Result<String> {
    let relative = safe_path(root, input)?;
    #[cfg(windows)]
    if root.join(&relative).try_exists()? {
        // Use the spelling stored on disk for both rule lookup and approval keys.
        let absolute = fs::canonicalize(root.join(&relative))?;
        let base = fs::canonicalize(root)?;
        return normalized(
            absolute
                .strip_prefix(base)
                .context("Selected path is outside the project")?,
        );
    }
    Ok(relative)
}

fn relative_to<'a>(root: &Path, path: &'a Path) -> Result<&'a Path> {
    if let Ok(relative) = path.strip_prefix(root) {
        return Ok(relative);
    }
    #[cfg(windows)]
    if let Some(root) = root.to_str().and_then(|path| path.strip_prefix(r"\\?\"))
        && let Ok(relative) = path.strip_prefix(Path::new(root))
    {
        return Ok(relative);
    }
    Ok(path.strip_prefix(root)?)
}

fn normalized(path: &Path) -> Result<String> {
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

fn excluded(path: &str) -> bool {
    path.split('/').any(|part| {
        part == ".git"
            || part == ".sizecheck"
            || cfg!(windows)
                && (part.eq_ignore_ascii_case(".git") || part.eq_ignore_ascii_case(".sizecheck"))
    })
}

fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // A junction is a reparse point even when it is not reported as a symbolic link.
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    metadata.is_symlink()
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
        load: impl Fn(&Path) -> Result<Option<Gitignore>>,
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
    let mut builder = GitignoreBuilder::new(directory);
    if let Some(error) = builder.add(&path) {
        return Err(error).with_context(|| format!("Cannot read '{}'", path.display()));
    }
    Ok(Some(builder.build()?))
}

fn collect_path(
    root: &Path,
    input: &str,
    ignores: &mut IgnoreRules,
    selection: &mut Selection,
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
        walk(root, &absolute, selection);
    } else if metadata.is_file() {
        selection.paths.push(path);
    }
    Ok(())
}

fn walk(root: &Path, start: &Path, selection: &mut Selection) {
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

fn unique(paths: Vec<String>) -> BTreeSet<String> {
    paths.into_iter().collect()
}

#[cfg(test)]
mod tests;
