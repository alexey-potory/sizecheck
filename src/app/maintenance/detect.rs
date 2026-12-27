use crate::shared::workspace::is_link;
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::{
    fs::{self, Metadata},
    io::ErrorKind,
    path::Path,
};

pub(super) fn profile(root: &Path) -> Result<Option<&'static str>> {
    let ancestors: Vec<_> = root.ancestors().collect();
    for path in ancestors.into_iter().rev() {
        if !is_directory(path)? {
            return Ok(None);
        }
    }

    let mut matches = Vec::new();
    if is_file(&root.join("Cargo.toml"))? {
        matches.push("rust");
    }
    if nextjs(root)? {
        matches.push("nextjs");
    }
    if is_directory(&root.join("Assets"))?
        && is_directory(&root.join("ProjectSettings"))?
        && is_file(&root.join("ProjectSettings/ProjectVersion.txt"))?
    {
        matches.push("unity");
    }

    match matches.as_slice() {
        [] => Ok(None),
        [name] => Ok(Some(name)),
        _ => bail!(
            "Multiple project profiles detected ({}). Select one with --profile NAME or disable detection with --profile none.",
            matches.join(", ")
        ),
    }
}

fn nextjs(root: &Path) -> Result<bool> {
    for marker in ["next.config.js", "next.config.mjs", "next.config.ts"] {
        if is_file(&root.join(marker))? {
            return Ok(true);
        }
    }

    let manifest = root.join("package.json");
    if !is_file(&manifest)? {
        return Ok(false);
    }
    let bytes = fs::read(&manifest)
        .with_context(|| format!("Cannot read '{}' for profile detection", manifest.display()))?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let Ok(data) = serde_json::from_slice::<Value>(bytes) else {
        return Ok(false);
    };
    Ok(["dependencies", "devDependencies"].iter().any(|key| {
        data.get(*key)
            .and_then(|dependencies| dependencies.get("next"))
            .and_then(Value::as_str)
            .is_some_and(|version| !version.trim().is_empty())
    }))
}

fn marker(path: &Path) -> Result<Option<Metadata>> {
    match path.symlink_metadata() {
        Ok(metadata) if is_link(&metadata) => Ok(None),
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error)
            .with_context(|| format!("Cannot inspect '{}' for profile detection", path.display())),
    }
}

fn is_directory(path: &Path) -> Result<bool> {
    Ok(marker(path)?.is_some_and(|metadata| metadata.is_dir()))
}

fn is_file(path: &Path) -> Result<bool> {
    Ok(marker(path)?.is_some_and(|metadata| metadata.is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> tempfile::TempDir {
        tempfile::tempdir_in(fs::canonicalize(std::env::temp_dir()).unwrap()).unwrap()
    }

    #[test]
    fn detects_a_root_manifest_without_searching_subprojects() {
        let project = project();
        let nested = project.path().join("tools");
        fs::create_dir(&nested).unwrap();
        fs::write(nested.join("Cargo.toml"), "").unwrap();
        assert_eq!(profile(project.path()).unwrap(), None);
        fs::write(project.path().join("Cargo.toml"), "").unwrap();
        assert_eq!(profile(project.path()).unwrap(), Some("rust"));
    }

    #[test]
    fn detects_next_only_from_config_or_a_declared_dependency() {
        let project = project();
        let manifest = project.path().join("package.json");
        for contents in [
            r#"{"scripts":{"dev":"next dev"}}"#,
            r#"{"dependencies":{"next-navigation":"1"}}"#,
            r#"{"devDependencies":{"next":null}}"#,
            r#"{"dependencies":{"next":"1"}"#,
        ] {
            fs::write(&manifest, contents).unwrap();
            assert_eq!(profile(project.path()).unwrap(), None);
        }
        fs::write(
            &manifest,
            "\u{feff}{\"devDependencies\":{\"next\":\"workspace:*\"}}",
        )
        .unwrap();
        assert_eq!(profile(project.path()).unwrap(), Some("nextjs"));
        fs::remove_file(manifest).unwrap();
        fs::write(project.path().join("next.config.ts"), "").unwrap();
        assert_eq!(profile(project.path()).unwrap(), Some("nextjs"));
    }

    #[test]
    fn requires_both_unity_markers_and_reports_ambiguity() {
        let project = project();
        let root = project.path();
        fs::create_dir(root.join("ProjectSettings")).unwrap();
        fs::write(root.join("ProjectSettings/ProjectVersion.txt"), "").unwrap();
        assert_eq!(profile(root).unwrap(), None);
        fs::create_dir(root.join("Assets")).unwrap();
        assert_eq!(profile(root).unwrap(), Some("unity"));

        fs::write(root.join("Cargo.toml"), "").unwrap();
        let error = profile(root).unwrap_err().to_string();
        for detail in ["rust", "unity", "--profile NAME", "--profile none"] {
            assert!(error.contains(detail), "{error}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn ignores_linked_markers_and_their_parent_directories() {
        use std::os::unix::fs::symlink;

        let project = project();
        let root = project.path();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("Cargo.toml"), "").unwrap();
        fs::write(outside.path().join("ProjectVersion.txt"), "").unwrap();
        fs::create_dir(root.join("Assets")).unwrap();
        symlink(outside.path().join("Cargo.toml"), root.join("Cargo.toml")).unwrap();
        symlink(outside.path(), root.join("ProjectSettings")).unwrap();
        assert_eq!(profile(root).unwrap(), None);
        assert_eq!(profile(&root.join("ProjectSettings")).unwrap(), None);
    }
}
