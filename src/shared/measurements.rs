use std::{
    fs::{self, File, Metadata},
    io::Read,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use super::{
    cache::{Cache, Snapshot},
    counting::{count, detect_language, language_name},
};

#[derive(Clone, Debug, Serialize)]
pub struct Measurement {
    pub code: u64,
    pub blank: u64,
    pub comments: u64,
    pub hash: String,
    pub language: String,
    pub previous: Option<u64>,
    pub cached: bool,
}

pub struct Measurements {
    root: PathBuf,
    cache: Option<Cache>,
    read_only: bool,
    no_cache: bool,
}

impl Measurements {
    pub fn open(root: &Path, read_only: bool, no_cache: bool) -> Result<Self> {
        let cache = match Cache::open(root, read_only) {
            Ok(cache) => cache,
            Err(_) if no_cache => None,
            Err(error) => return Err(error),
        };
        Ok(Self {
            root: root.into(),
            cache,
            read_only,
            no_cache,
        })
    }

    pub fn measure(&mut self, path: &str, staged: Option<&[u8]>) -> Result<Option<Measurement>> {
        let language = detect_language(path);
        let name = language_name(language);
        if let Some(bytes) = staged {
            return new_measurement(language, bytes, None, fingerprint(bytes))
                .with_context(|| format!("Cannot measure staged file '{path}'"));
        }

        let full_path = self.root.join(path);
        let inspect = || -> Result<Metadata> {
            let metadata = fs::symlink_metadata(&full_path)
                .with_context(|| format!("Cannot inspect '{}'", full_path.display()))?;
            ensure!(
                metadata.is_file(),
                "'{}' is not a regular file.",
                full_path.display()
            );
            Ok(metadata)
        };
        let metadata = inspect()?;
        let previous = match &self.cache {
            Some(cache) => match cache.lookup(path, name) {
                Ok(previous) => previous,
                Err(_) if self.no_cache => {
                    self.cache = None;
                    None
                }
                Err(error) => return Err(error),
            },
            None => None,
        };
        let modified = modified_at(&metadata);
        if !self.no_cache
            && let Some(Snapshot {
                size,
                modified: saved_modified,
                measurement,
            }) = &previous
            && modified.is_some()
            && modified == *saved_modified
            && metadata.len() == *size
        {
            return Ok(Some(measurement.clone()));
        }

        let mut file = File::open(&full_path)
            .with_context(|| format!("Cannot open '{}'", full_path.display()))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .with_context(|| format!("Cannot read '{}'", full_path.display()))?;
        let after = inspect()?;
        let size = bytes.len() as u64;
        ensure!(
            metadata.len() == size && size == after.len() && modified == modified_at(&after),
            "'{}' changed while it was read. Run the check again.",
            full_path.display()
        );
        let hash = fingerprint(&bytes);
        let measurement = match previous {
            Some(snapshot) if !self.no_cache && snapshot.measurement.hash == hash => {
                Some(snapshot.measurement)
            }
            snapshot => new_measurement(
                language,
                &bytes,
                snapshot.map(|row| row.measurement.code),
                hash,
            )
            .with_context(|| format!("Cannot measure '{path}'"))?,
        };
        if let Some(measurement) = &measurement
            && !self.read_only
            && let Some(cache) = &self.cache
        {
            cache.save(path, size, modified, measurement)?;
        }
        Ok(measurement)
    }
}

fn modified_at(metadata: &Metadata) -> Option<i64> {
    let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(modified.as_nanos()).ok()
}

fn fingerprint(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

fn new_measurement(
    language: Option<tokei::LanguageType>,
    bytes: &[u8],
    previous: Option<u64>,
    hash: String,
) -> Result<Option<Measurement>> {
    let Some((code, blank, comments)) = count(language, bytes) else {
        let binary = bytes
            .iter()
            .any(|byte| byte.is_ascii_control() && !byte.is_ascii_whitespace());
        ensure!(
            binary,
            "Unsupported text encoding. Save the file as UTF-8 or UTF-16 with a byte order mark."
        );
        return Ok(None);
    };
    Ok(Some(Measurement {
        code,
        blank,
        comments,
        hash,
        language: language_name(language).into(),
        previous,
        cached: false,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::cache_health;

    #[test]
    fn caches_last_measurement_across_process_lifetimes() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("main.rs");
        fs::write(&path, "let x = 1;\n").unwrap();
        let mut measurements = Measurements::open(root.path(), false, false).unwrap();
        let result = measurements.measure("main.rs", None).unwrap().unwrap();
        assert_eq!(result.code, 1);
        assert!(!result.cached);
        assert_eq!(result.previous, None);
        drop(measurements);
        let mut measurements = Measurements::open(root.path(), false, false).unwrap();
        let result = measurements.measure("main.rs", None).unwrap().unwrap();
        assert!(result.cached);
        fs::write(&path, "let x = 1;\nlet y = x;\n").unwrap();
        let result = measurements.measure("main.rs", None).unwrap().unwrap();
        assert_eq!(result.code, 2);
        assert_eq!(result.previous, Some(1));
        assert!(!result.cached);
    }

    #[test]
    fn staged_and_read_only_checks_leave_disk_unchanged() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.rs"), "// worktree comment").unwrap();
        let mut measurements = Measurements::open(root.path(), true, false).unwrap();
        let result = measurements
            .measure("main.rs", Some(b"fn test() {}"))
            .unwrap()
            .unwrap();
        assert_eq!(result.code, 1);
        assert_eq!(result.previous, None);
        let result = measurements.measure("main.rs", None).unwrap().unwrap();
        assert_eq!(result.code, 0);
        assert!(!root.path().join(".sizecheck").exists());
    }

    #[test]
    fn recounts_from_content_when_cache_is_disabled() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("main.rs");
        fs::write(&path, "// comment").unwrap();
        let saved_time = fs::metadata(&path).unwrap().modified().unwrap();
        let mut measurements = Measurements::open(root.path(), false, false).unwrap();
        assert_eq!(
            measurements.measure("main.rs", None).unwrap().unwrap().code,
            0
        );
        fs::write(&path, "fn test() ").unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(saved_time)
            .unwrap();
        drop(measurements);
        let mut measurements = Measurements::open(root.path(), true, true).unwrap();
        let result = measurements.measure("main.rs", None).unwrap().unwrap();
        assert_eq!(result.code, 1);
        assert!(!result.cached);
    }

    #[test]
    fn doctor_reports_corruption_and_writable_check_rebuilds_cache() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join(".sizecheck/local");
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("cache.sqlite");
        fs::write(&path, "malformed").unwrap();
        assert!(cache_health(root.path()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "malformed");
        drop(Measurements::open(root.path(), false, false).unwrap());
        cache_health(root.path()).unwrap();
    }

    #[test]
    fn forced_recount_ignores_an_incompatible_cache_without_replacing_it() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join(".sizecheck/local");
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("cache.sqlite");
        let db = rusqlite::Connection::open(&path).unwrap();
        db.pragma_update(None, "user_version", 100).unwrap();
        drop(db);
        fs::write(root.path().join("main.rs"), "fn main() {}\n").unwrap();
        let before = fs::read(&path).unwrap();
        for read_only in [true, false] {
            let mut measurements = Measurements::open(root.path(), read_only, true).unwrap();
            let result = measurements.measure("main.rs", None).unwrap().unwrap();
            assert_eq!(result.code, 1);
            assert_eq!(result.previous, None);
            assert_eq!(fs::read(&path).unwrap(), before);
            assert!(cache_health(root.path()).is_err());
        }
    }
}
