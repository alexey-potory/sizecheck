use crate::shared::workspace::is_link;
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::Path,
};
use tempfile::NamedTempFile;

pub fn read(path: &Path) -> Result<Option<String>> {
    match path.symlink_metadata() {
        Ok(metadata) => ensure!(
            metadata.is_file() && !is_link(&metadata),
            "Cannot edit '{}'. Expected a regular configuration file",
            path.display()
        ),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("Cannot inspect '{}'", path.display()));
        }
    }
    fs::read_to_string(path)
        .map(Some)
        .with_context(|| format!("Cannot read '{}' as UTF-8", path.display()))
}

pub fn save(path: &Path, original: Option<&str>, rendered: &str) -> Result<()> {
    let directory = path
        .parent()
        .context("Configuration has no parent directory")?;
    fs::create_dir_all(directory)
        .with_context(|| format!("Cannot create '{}'", directory.display()))?;
    let mut temporary = NamedTempFile::new_in(directory).with_context(|| {
        format!(
            "Cannot prepare a configuration update in '{}'",
            directory.display()
        )
    })?;
    temporary
        .write_all(rendered.as_bytes())
        .with_context(|| format!("Cannot prepare '{}'", path.display()))?;
    if original.is_some() {
        let permissions = fs::symlink_metadata(path)
            .with_context(|| format!("Cannot inspect permissions for '{}'", path.display()))?
            .permissions();
        ensure!(
            !permissions.readonly(),
            "Cannot update '{}'. Make the configuration writable and retry",
            path.display()
        );
        temporary
            .as_file()
            .set_permissions(permissions)
            .with_context(|| format!("Cannot preserve permissions for '{}'", path.display()))?;
    }
    temporary
        .as_file()
        .sync_all()
        .with_context(|| format!("Cannot save '{}'", path.display()))?;
    ensure!(
        read(path)?.as_deref() == original,
        "'{}' changed while sizecheck was preparing the update. Retry the command",
        path.display()
    );
    let written = if original.is_some() {
        temporary.persist(path)
    } else {
        temporary.persist_noclobber(path)
    };
    written
        .map_err(|error| error.error)
        .with_context(|| format!("Cannot update '{}'", path.display()))?;
    Ok(())
}
