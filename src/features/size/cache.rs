use crate::shared::workspace::Stamp;
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, Error, ErrorCode, OpenFlags, OptionalExtension, params};

use super::measurements::Measurement;

const SCHEMA_VERSION: i64 = 1;
const COUNTER_VERSION: i64 = 2;
const CACHE_PATH: &str = ".sizecheck/local/cache.sqlite";
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS measurements (
    path TEXT PRIMARY KEY NOT NULL,
    head TEXT,
    hash TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    modified_at INTEGER,
    language TEXT NOT NULL,
    code_lines INTEGER NOT NULL CHECK (code_lines >= 0),
    blank_lines INTEGER NOT NULL CHECK (blank_lines >= 0),
    comment_lines INTEGER NOT NULL CHECK (comment_lines >= 0),
    counter_version INTEGER NOT NULL
) STRICT";
const LOOKUP: &str = "
SELECT hash, size_bytes, modified_at, language, code_lines, blank_lines, comment_lines, head IS ?4
FROM measurements WHERE path = ?1 AND counter_version = ?2 AND language = ?3";

pub(super) struct Snapshot {
    pub stamp: Option<Stamp>,
    pub measurement: Measurement,
}

pub(super) struct Cache {
    db: Connection,
    path: PathBuf,
}

impl Cache {
    pub fn open(root: &Path, read_only: bool) -> Result<Option<Self>> {
        let path = root.join(CACHE_PATH);
        ensure_cache_path(root)?;
        match Self::connect(&path, read_only) {
            Ok(cache) => Ok(cache),
            Err(error) if corruption(&error) => {
                if read_only {
                    return Ok(None);
                }
                fs::remove_file(&path)
                    .with_context(|| format!("Cannot rebuild cache '{}'", path.display()))?;
                Self::connect(&path, false)
            }
            Err(error) => Err(error),
        }
    }

    fn connect(path: &Path, read_only: bool) -> Result<Option<Self>> {
        if read_only && !path.try_exists()? {
            return Ok(None);
        }
        let flags = if read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } else {
            let parent = path
                .parent()
                .context("Cache path has no parent directory")?;
            fs::create_dir_all(parent)
                .with_context(|| format!("Cannot create cache directory '{}'", parent.display()))?;
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
        };
        let open = || -> Result<Self> {
            let db = Connection::open_with_flags(path, flags)?;
            db.busy_timeout(Duration::from_secs(5))?;
            db.pragma_update(None, "trusted_schema", false)?;
            let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
            if !read_only && version == 0 {
                db.execute_batch(SCHEMA)?;
                db.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            } else {
                ensure!(
                    version == SCHEMA_VERSION,
                    "Unsupported cache schema version {version}. Remove the local cache to rebuild it."
                );
            }
            if let Err(error) = db.prepare(LOOKUP) {
                if let Error::SqlInputError { msg, .. } = error {
                    bail!(
                        "Invalid measurements table ({msg}). Remove the local cache to rebuild it."
                    );
                }
                return Err(error.into());
            }
            if !read_only {
                // Cached counts are disposable after an interrupted write.
                db.pragma_update(None, "synchronous", "OFF")?;
                // A new HEAD can require updating every row. Commit once per check.
                db.execute_batch("BEGIN")?;
            }
            Ok(Self {
                db,
                path: path.into(),
            })
        };
        open()
            .map(Some)
            .with_context(|| format!("Cannot open cache '{}'", path.display()))
    }

    pub fn lookup(
        &self,
        path: &str,
        language: &str,
        head: Option<&str>,
    ) -> Result<Option<Snapshot>> {
        let result = self
            .db
            .prepare_cached(LOOKUP)?
            .query_row(params![path, COUNTER_VERSION, language, head], |row| {
                let unsigned = |index: usize| {
                    let value = row.get::<_, i64>(index)?;
                    u64::try_from(value).map_err(|_| Error::IntegralValueOutOfRange(index, value))
                };
                let code = unsigned(4)?;
                // Across commits only a matching content hash can validate counts.
                let same_head: bool = row.get(7)?;
                Ok(Snapshot {
                    stamp: same_head.then_some(Stamp {
                        size: unsigned(1)?,
                        modified: row.get(2)?,
                    }),
                    measurement: Measurement {
                        hash: row.get(0)?,
                        language: row.get(3)?,
                        code,
                        blank: unsigned(5)?,
                        comments: unsigned(6)?,
                        previous: same_head.then_some(code),
                        cached: true,
                    },
                })
            })
            .optional();
        result.with_context(|| format!("Cannot read cache '{}' for '{path}'", self.path.display()))
    }

    pub fn save(
        &self,
        path: &str,
        stamp: Stamp,
        measurement: &Measurement,
        head: Option<&str>,
    ) -> Result<()> {
        self.db
            .prepare_cached(
                "
            INSERT INTO measurements (path, hash, size_bytes, modified_at, language,
                code_lines, blank_lines, comment_lines, counter_version, head)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
            ON CONFLICT (path) DO UPDATE SET hash = excluded.hash, size_bytes = excluded.size_bytes,
                modified_at = excluded.modified_at, language = excluded.language,
                code_lines = excluded.code_lines, blank_lines = excluded.blank_lines,
                comment_lines = excluded.comment_lines, counter_version = excluded.counter_version,
                head = excluded.head",
            )?
            .execute(params![
                path,
                measurement.hash,
                i64::try_from(stamp.size)?,
                stamp.modified,
                measurement.language,
                i64::try_from(measurement.code)?,
                i64::try_from(measurement.blank)?,
                i64::try_from(measurement.comments)?,
                COUNTER_VERSION,
                head,
            ])
            .with_context(|| {
                format!("Cannot update cache '{}' for '{path}'", self.path.display())
            })?;
        Ok(())
    }

    pub fn commit(self, project_paths: Option<&[String]>) -> Result<()> {
        if let Some(paths) = project_paths {
            self.retain_paths(paths)
                .with_context(|| format!("Cannot prune cache '{}'", self.path.display()))?;
        }
        self.db
            .execute_batch("COMMIT")
            .with_context(|| format!("Cannot save cache '{}'", self.path.display()))
    }

    fn retain_paths(&self, sorted_paths: &[String]) -> rusqlite::Result<()> {
        let mut obsolete = Vec::new();
        let mut query = self.db.prepare("SELECT path FROM measurements")?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let path: String = row.get(0)?;
            if sorted_paths.binary_search(&path).is_err() {
                obsolete.push(path);
            }
        }
        let mut delete = self
            .db
            .prepare("DELETE FROM measurements WHERE path = ?1")?;
        for path in obsolete {
            delete.execute([path])?;
        }
        Ok(())
    }
}

fn corruption(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<Error>(),
        Some(Error::SqliteFailure(code, _))
            if matches!(code.code, ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

fn ensure_cache_path(root: &Path) -> Result<()> {
    for (name, directory) in [
        (".sizecheck", true),
        (".sizecheck/local", true),
        (CACHE_PATH, false),
    ] {
        let path = root.join(name);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => {
                return Err(error).with_context(|| format!("Cannot inspect '{}'", path.display()));
            }
        };
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
            if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                bail!("Cache path '{}' is a reparse point.", path.display());
            }
        }
        let valid = if directory {
            metadata.is_dir()
        } else {
            metadata.is_file()
        };
        ensure!(
            valid,
            "Unexpected file type for cache path '{}'.",
            path.display()
        );
    }
    Ok(())
}

pub fn cache_health(root: &Path) -> Result<()> {
    ensure_cache_path(root)?;
    let Some(cache) = Cache::connect(&root.join(CACHE_PATH), true)? else {
        return Ok(());
    };
    let health: String = cache
        .db
        .pragma_query_value(None, "quick_check", |row| row.get(0))
        .with_context(|| format!("Cannot inspect cache '{}'", cache.path.display()))?;
    if health != "ok" {
        bail!(
            "Cache '{}' failed its integrity check. Remove it and run a check to rebuild it.",
            cache.path.display()
        );
    }
    Ok(())
}
