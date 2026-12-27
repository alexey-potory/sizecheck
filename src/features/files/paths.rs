#[cfg(any(windows, target_os = "macos"))]
use crate::shared::workspace::disk_spelling;
use crate::shared::workspace::{is_link, normalized};
use anyhow::{Context, Result, ensure};
use std::{io::ErrorKind, path::Path};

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
    #[cfg(any(windows, target_os = "macos"))]
    if root.join(&relative).try_exists()? {
        return disk_spelling(root, &relative);
    }
    Ok(relative)
}

pub(super) fn relative_to<'a>(root: &Path, path: &'a Path) -> Result<&'a Path> {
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

pub(super) fn excluded(path: &str) -> bool {
    path.split('/').any(|part| {
        part == ".git"
            || part == ".sizecheck"
            || cfg!(windows)
                && (part.eq_ignore_ascii_case(".git") || part.eq_ignore_ascii_case(".sizecheck"))
    })
}
