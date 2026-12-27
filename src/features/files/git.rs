mod batch;
mod history;
mod renames;
mod staged;

pub use history::{Tree, history};
pub(super) use renames::Rename;
pub use renames::working_renames;
pub(super) use staged::{Staged, staged};

use anyhow::{Context, Result, bail};
use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
};

use super::{Selection, normalized};

pub fn git_root(dir: &Path) -> Option<PathBuf> {
    let bytes = git(dir, &["rev-parse", "--show-toplevel"]).ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    Some(PathBuf::from(text.trim_end_matches(['\r', '\n'])))
}

fn command(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .args([
            "--no-optional-locks",
            "--literal-pathspecs",
            "-c",
            "core.quotePath=false",
        ])
        .current_dir(dir);
    command
}

fn historical_command(root: &Path) -> Command {
    let mut command = command(root);
    // A partial clone may otherwise write objects while answering a read.
    command.env("GIT_NO_LAZY_FETCH", "1");
    command
}

fn output(dir: &Path, args: &[&str]) -> Result<Output> {
    run(dir, command(dir), args)
}

fn run(dir: &Path, mut command: Command, args: &[&str]) -> Result<Output> {
    command.args(args).output().with_context(|| {
        format!(
            "Cannot run Git in '{}'. Install Git and check PATH",
            dir.display()
        )
    })
}

fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>> {
    stdout(dir, args, output(dir, args)?)
}

fn stdout(dir: &Path, args: &[&str], result: Output) -> Result<Vec<u8>> {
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

fn head(root: &Path) -> Result<Option<String>> {
    let result = output(root, &["rev-parse", "--verify", "--quiet", "HEAD"])?;
    match result.status.code() {
        Some(0) => Ok(Some(String::from_utf8(result.stdout)?.trim().to_owned())),
        Some(1) => Ok(None),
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
    changed_from(root, head(root)?.as_deref())
}

fn changed_from(root: &Path, head: Option<&str>) -> Result<Selection> {
    let mut selection = Selection::default();
    let tracked = if let Some(head) = head {
        git(
            root,
            &[
                "diff",
                head,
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
