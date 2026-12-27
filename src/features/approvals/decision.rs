use super::{Book, Entry};
use crate::shared::{Measurement, Rule};
use anyhow::Result;
use serde::Serialize;

pub struct FileReview<'a> {
    pub path: &'a str,
    pub renamed_from: Option<&'a str>,
    pub count: &'a Measurement,
    pub rule: &'a Rule,
}

#[derive(Serialize)]
pub struct Finding {
    path: String,
    lines: u64,
    previous_lines: Option<u64>,
    threshold: u64,
    limit: u64,
    ceiling: Option<u64>,
    pub excess: u64,
    pub reason: &'static str,
    pub review_id: String,
}

#[derive(Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Change {
    Renamed {
        path: String,
        from: String,
    },
    Removed {
        path: String,
        reason: &'static str,
    },
    Lowered {
        path: String,
        previous_ceiling: u64,
        ceiling: u64,
    },
    Baseline {
        path: String,
        ceiling: u64,
    },
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Preview,
    Update,
    Baseline,
}

impl FileReview<'_> {
    fn key(&self) -> &str {
        self.renamed_from.unwrap_or(self.path)
    }

    pub fn entry<'a>(&self, book: &'a Book) -> Option<&'a Entry> {
        book.files
            .get(self.path)
            .or_else(|| book.files.get(self.key()))
    }

    pub fn finding(&self, book: &Book) -> Option<Finding> {
        self.evaluate(self.entry(book))
    }

    fn evaluate(&self, entry: Option<&Entry>) -> Option<Finding> {
        let lines = self.count.code;
        let threshold = self.rule.threshold;
        let ceiling = entry
            .filter(|item| threshold >= item.threshold)
            .map(|item| item.ceiling);
        let limit = threshold.max(ceiling.unwrap_or_default());
        if lines <= limit {
            return None;
        }
        let reason = match entry {
            Some(item) if threshold < item.threshold => "threshold_tightened",
            Some(item) if threshold < item.ceiling => "ceiling_exceeded",
            None if self.count.previous.is_some_and(|n| n <= threshold) => "threshold_crossed",
            _ => "above_threshold",
        };
        // The snapshot excludes local cache history so review IDs survive a cache reset.
        let snapshot = serde_json::json!([self.path, self.count.hash, lines, self.rule, entry]);
        let hash = blake3::hash(snapshot.to_string().as_bytes());
        Some(Finding {
            path: self.path.into(),
            lines,
            previous_lines: self.count.previous,
            threshold,
            limit,
            ceiling,
            excess: lines - limit,
            reason,
            review_id: format!("{hash}:{}", self.path),
        })
    }

    pub fn approve(&self, book: &mut Book, origin: &str, reason: &str) -> Result<()> {
        let approved = Entry::new(self.count.code, self.rule.threshold, origin, reason)?;
        book.files.remove(self.key());
        book.files.insert(self.path.into(), approved);
        Ok(())
    }

    pub fn record(
        &self,
        book: &mut Book,
        mode: Mode,
        changes: &mut Vec<Change>,
    ) -> Result<Option<Finding>> {
        let path = self.path;
        if let Some(from) = self.renamed_from
            && let Some(entry) = book.files.remove(from)
        {
            book.files.insert(path.into(), entry);
            changes.push(Change::Renamed {
                path: path.into(),
                from: from.into(),
            });
        }
        let lines = self.count.code;
        let threshold = self.rule.threshold;
        let entry = book.files.get_mut(path);
        // Preview IDs must refer to the current exception, even when proposing a reduction.
        let preview = (mode == Mode::Preview).then(|| self.evaluate(entry.as_deref()));
        match entry {
            Some(item) if lines <= threshold.max(item.threshold) => {
                let reason = if lines <= threshold {
                    "within_threshold"
                } else {
                    "within_original_threshold"
                };
                book.files.remove(path);
                changes.push(Change::Removed {
                    path: path.into(),
                    reason,
                });
            }
            Some(item) if lines < item.ceiling => {
                changes.push(Change::Lowered {
                    path: path.into(),
                    previous_ceiling: item.ceiling,
                    ceiling: lines,
                });
                item.ceiling = lines;
            }
            None if mode == Mode::Baseline && lines > threshold => {
                let entry = Entry::new(
                    lines,
                    threshold,
                    "baseline",
                    "Initial project size, pending review.",
                )?;
                book.files.insert(path.into(), entry);
                changes.push(Change::Baseline {
                    path: path.into(),
                    ceiling: lines,
                });
            }
            _ => {}
        }
        Ok(preview.unwrap_or_else(|| self.evaluate(book.files.get(path))))
    }
}
