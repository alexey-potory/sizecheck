mod renames;

pub use renames::renames;

use anyhow::{Context, Result, bail, ensure};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    process::{Command, Output},
};

use super::{IgnoreRules, Selection, excluded, normalized, unique};

pub fn git_root(dir: &Path) -> Option<PathBuf> {
    let bytes = git(dir, &["rev-parse", "--show-toplevel"]).ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    Some(PathBuf::from(text.trim_end_matches(['\r', '\n'])))
}

fn output(dir: &Path, args: &[&str]) -> Result<Output> {
    Command::new("git")
        .args([
            "--no-optional-locks",
            "--literal-pathspecs",
            "-c",
            "core.quotePath=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .with_context(|| {
            format!(
                "Cannot run Git in '{}'. Install Git and check PATH",
                dir.display()
            )
        })
}

fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let result = output(dir, args)?;
    if !result.status.success() {
        let error = String::from_utf8_lossy(&result.stderr);
        bail!(
            "Git {} failed in '{}': {}",
            args.first().unwrap_or(&""),
            dir.display(),
            error.trim()
        );
    }
    Ok(result.stdout)
}

fn has_head(root: &Path) -> Result<bool> {
    let result = output(root, &["rev-parse", "--verify", "--quiet", "HEAD"])?;
    match result.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => bail!(
            "Cannot find Git HEAD in '{}': {}",
            root.display(),
            String::from_utf8_lossy(&result.stderr).trim()
        ),
    }
}

fn records(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    data.split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
}

fn decode_path(data: &[u8]) -> Result<String> {
    normalized(Path::new(
        std::str::from_utf8(data).context("Git path is not valid UTF-8")?,
    ))
}

fn name_list(data: &[u8], selection: &mut Selection) {
    for record in records(data) {
        match decode_path(record) {
            Ok(path) => selection.paths.push(path),
            Err(error) => selection.errors.push(format!("{error:#}")),
        }
    }
}

pub(super) fn changed(root: &Path) -> Result<Selection> {
    let mut selection = Selection::default();
    let tracked = if has_head(root)? {
        git(
            root,
            &[
                "diff",
                "HEAD",
                "--name-only",
                "-z",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
                "--diff-filter=ACMTU",
                "--relative",
                "--",
                ".",
            ],
        )?
    } else {
        git(root, &["ls-files", "-z", "--", "."])?
    };
    name_list(&tracked, &mut selection);
    let untracked = git(
        root,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            ".",
        ],
    )?;
    name_list(&untracked, &mut selection);
    Ok(selection)
}

pub(super) fn staged(root: &Path) -> Result<Selection> {
    let mut changed = Selection::default();
    let bytes = git(
        root,
        &[
            "diff",
            "--cached",
            "--name-only",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--diff-filter=ACMTU",
            "--relative",
            "--",
            ".",
        ],
    )?;
    name_list(&bytes, &mut changed);
    let changed_paths = unique(changed.paths);

    let mut selection = Selection {
        errors: changed.errors,
        ..Selection::default()
    };
    if changed_paths.is_empty() {
        return Ok(selection);
    }
    let index = git(root, &["ls-files", "--stage", "-z", "--", "."])?;
    let mut conflicts = BTreeSet::new();
    let mut ignore_blobs = HashMap::new();
    let mut candidates = Vec::new();
    for record in records(&index) {
        let (header, bytes) = split_record(record)?;
        let path = match decode_path(bytes) {
            Ok(path) => path,
            Err(_) => continue, // Invalid changed paths are already included in the errors.
        };
        if excluded(&path) {
            continue;
        }
        let (mode, object, stage) = fields(header)?;
        let regular = matches!(mode, "100644" | "100755");
        if stage == "0"
            && regular
            && Path::new(&path)
                .file_name()
                .is_some_and(|name| name == ".gitignore")
        {
            ignore_blobs.insert(path.clone(), object);
        }
        if !changed_paths.contains(&path) {
            continue;
        }
        if stage != "0" {
            conflicts.insert(path);
        } else if regular {
            candidates.push(path);
        }
    }
    let mut ignores = IgnoreRules::default();
    for path in candidates {
        match ignores.matches_with(root, &path, false, |directory| {
            read_index_ignore(root, directory, &ignore_blobs)
        }) {
            Ok(false) => selection.paths.push(path),
            Ok(true) => {}
            Err(error) => selection
                .errors
                .push(format!("Cannot check '{path}': {error:#}")),
        }
    }
    selection.errors.extend(
        conflicts
            .into_iter()
            .map(|path| format!("Cannot check '{path}' until its Git conflict is resolved")),
    );
    Ok(selection)
}

fn read_index_ignore(
    root: &Path,
    directory: &Path,
    blobs: &HashMap<String, &str>,
) -> Result<Option<Gitignore>> {
    let path = directory.join(".gitignore");
    let relative = normalized(path.strip_prefix(root)?)?;
    let Some(object) = blobs.get(&relative) else {
        return Ok(None);
    };
    let bytes = git(root, &["cat-file", "blob", object])?;
    let text = std::str::from_utf8(&bytes)
        .with_context(|| format!("Staged '{relative}' is not valid UTF-8"))?;
    let mut builder = GitignoreBuilder::new(directory);
    for line in text.lines() {
        builder
            .add_line(Some(path.clone()), line)
            .with_context(|| format!("Invalid pattern in staged '{relative}'"))?;
    }
    Ok(Some(builder.build()?))
}

pub fn staged_bytes(root: &Path, path: &str) -> Result<Vec<u8>> {
    ensure!(
        normalized(Path::new(path))? == path && !excluded(path),
        "Invalid staged path '{path}'"
    );
    git(root, &["cat-file", "blob", &format!(":./{path}")])
        .with_context(|| format!("Cannot read '{path}' from the Git index"))
}

fn split_record(record: &[u8]) -> Result<(&str, &[u8])> {
    let tab = record
        .iter()
        .position(|byte| *byte == b'\t')
        .context("Unexpected Git file record")?;
    Ok((std::str::from_utf8(&record[..tab])?, &record[tab + 1..]))
}

fn fields(header: &str) -> Result<(&str, &str, &str)> {
    let mut fields = header.split_whitespace();
    match (fields.next(), fields.next(), fields.next(), fields.next()) {
        (Some(mode), Some(object), Some(stage), None) => Ok((mode, object, stage)),
        _ => bail!("Unexpected Git file record"),
    }
}
