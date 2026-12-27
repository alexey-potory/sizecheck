use anyhow::{Context, Result, bail, ensure};
#[cfg(windows)]
use std::fs;
use std::{
    fs::Metadata,
    io::ErrorKind,
    path::{Component, Path},
};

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
        return disk_spelling(root, &relative);
    }
    Ok(relative)
}

pub fn exists_exact(root: &Path, path: &str) -> Result<bool> {
    let absolute = root.join(path);
    match absolute.symlink_metadata() {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("Cannot inspect '{path}'")),
        #[cfg(windows)]
        Ok(metadata) if !is_link(&metadata) => Ok(disk_spelling(root, path)? == path),
        Ok(_) => Ok(true),
    }
}

#[cfg(windows)]
pub(super) fn disk_spelling(root: &Path, path: &str) -> Result<String> {
    let absolute = fs::canonicalize(root.join(path))?;
    let base = fs::canonicalize(root)?;
    normalized(
        absolute
            .strip_prefix(base)
            .context("Selected path is outside the project")?,
    )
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

pub(super) fn normalized(path: &Path) -> Result<String> {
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

pub(super) fn excluded(path: &str) -> bool {
    path.split('/').any(|part| {
        part == ".git"
            || part == ".sizecheck"
            || cfg!(windows)
                && (part.eq_ignore_ascii_case(".git") || part.eq_ignore_ascii_case(".sizecheck"))
    })
}

pub(super) fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // A junction is a reparse point even when it is not reported as a symbolic link.
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    metadata.is_symlink()
}
