use super::{
    Inspection, Plan,
    cache::{Cache, Snapshot},
    counting::count,
    language::language_name,
};
use crate::shared::workspace::Source;
use anyhow::{Context, Result, ensure};
use std::path::Path;

#[derive(Clone, Debug)]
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
    cache: Option<Cache>,
    head: Option<String>,
    read_only: bool,
    no_cache: bool,
}

impl Measurements {
    pub fn uncached() -> Self {
        Self {
            cache: None,
            head: None,
            read_only: true,
            no_cache: true,
        }
    }

    pub fn open(
        root: &Path,
        read_only: bool,
        no_cache: bool,
        head: Option<String>,
    ) -> Result<Self> {
        let cache = match Cache::open(root, read_only) {
            Ok(cache) => cache,
            Err(_) if no_cache => None,
            Err(error) => return Err(error),
        };
        Ok(Self {
            cache,
            head,
            read_only,
            no_cache,
        })
    }

    /// Only a complete project scan can establish which paths disappeared.
    pub fn finish(self, project_paths: Option<&[String]>) -> Result<()> {
        if !self.read_only
            && let Some(cache) = self.cache
        {
            cache.commit(project_paths)?;
        }
        Ok(())
    }

    pub fn inspect<'a>(
        &mut self,
        source: &mut dyn Source,
        plan: Plan<'a>,
    ) -> Result<Option<Inspection<'a>>> {
        let count = self.measure(source, &plan)?;
        Ok(count.map(|count| Inspection {
            path: plan.path,
            rule: plan.rule,
            count,
        }))
    }

    fn measure(&mut self, source: &mut dyn Source, plan: &Plan<'_>) -> Result<Option<Measurement>> {
        let path = plan.path;
        let language = plan.language;
        let stamp = source.stamp(path)?;
        let name = language_name(language);
        let previous = match (&self.cache, stamp) {
            (Some(cache), Some(_)) => match cache.lookup(path, name, self.head.as_deref()) {
                Ok(previous) => previous,
                Err(_) if self.no_cache => {
                    self.cache = None;
                    None
                }
                Err(error) => return Err(error),
            },
            _ => None,
        };

        if !self.no_cache
            && let Some(stamp) = stamp
            && let Some(Snapshot {
                stamp: Some(saved),
                measurement,
            }) = &previous
            && stamp.modified.is_some()
            && stamp == *saved
        {
            return Ok(Some(measurement.clone()));
        }
        let bytes = source.read(path, stamp)?;
        let hash = fingerprint(&bytes);
        let measurement = match previous {
            Some(snapshot) if !self.no_cache && snapshot.measurement.hash == hash => {
                Some(snapshot.measurement)
            }
            snapshot => new_measurement(
                language,
                &bytes,
                snapshot.and_then(|row| row.measurement.previous),
                hash,
            )
            .with_context(|| format!("Cannot measure '{path}'"))?,
        };
        if let Some(measurement) = &measurement
            && let Some(stamp) = stamp
            && !self.read_only
            && let Some(cache) = &self.cache
        {
            cache.save(path, stamp, measurement, self.head.as_deref())?;
        }
        Ok(measurement)
    }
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
    use crate::{
        features::size::{cache_health, plan},
        shared::{Config, workspace::Worktree},
    };
    use std::fs::{self, File};

    fn inspect(measurements: &mut Measurements, root: &Path) -> Measurement {
        let config = Config::load(root).unwrap();
        let target = plan(&config, "main.rs").unwrap().unwrap();
        measurements
            .inspect(&mut Worktree::new(root), target)
            .unwrap()
            .unwrap()
            .count
    }

    #[test]
    fn caches_last_measurement_across_process_lifetimes() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("main.rs");
        fs::write(&path, "let x = 1;\n").unwrap();
        let mut measurements = Measurements::open(root.path(), false, false, None).unwrap();
        let result = inspect(&mut measurements, root.path());
        assert_eq!(result.code, 1);
        assert!(!result.cached);
        assert_eq!(result.previous, None);
        measurements.finish(None).unwrap();
        let mut measurements = Measurements::open(root.path(), false, false, None).unwrap();
        let result = inspect(&mut measurements, root.path());
        assert!(result.cached);
        fs::write(&path, "let x = 1;\nlet y = x;\n").unwrap();
        let result = inspect(&mut measurements, root.path());
        assert_eq!(result.code, 2);
        assert_eq!(result.previous, Some(1));
        assert!(!result.cached);
    }

    #[test]
    fn read_only_check_leaves_disk_unchanged() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.rs"), "// worktree comment").unwrap();
        let mut measurements = Measurements::open(root.path(), true, false, None).unwrap();
        let result = inspect(&mut measurements, root.path());
        assert_eq!(result.code, 0);
        assert!(!root.path().join(".sizecheck").exists());
    }

    #[test]
    fn recounts_from_content_when_cache_is_disabled() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("main.rs");
        fs::write(&path, "// comment").unwrap();
        let saved_time = fs::metadata(&path).unwrap().modified().unwrap();
        let mut measurements = Measurements::open(root.path(), false, false, None).unwrap();
        assert_eq!(inspect(&mut measurements, root.path()).code, 0);
        fs::write(&path, "fn test() ").unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(saved_time)
            .unwrap();
        measurements.finish(None).unwrap();
        let mut measurements = Measurements::open(root.path(), true, true, None).unwrap();
        let result = inspect(&mut measurements, root.path());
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
        drop(Measurements::open(root.path(), false, false, None).unwrap());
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
            let mut measurements = Measurements::open(root.path(), read_only, true, None).unwrap();
            let result = inspect(&mut measurements, root.path());
            assert_eq!(result.code, 1);
            assert_eq!(result.previous, None);
            assert_eq!(fs::read(&path).unwrap(), before);
            assert!(cache_health(root.path()).is_err());
        }
    }
}
