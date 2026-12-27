use super::{request::CheckRequest, review::Renames};
use crate::{
    features::{
        approvals::{Book, Change, FileReview, Finding, Mode},
        files::{self, Scope},
    },
    shared::{Config, Measurements},
};
use anyhow::Result;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Default)]
struct Report {
    checked: usize,
    cached: usize,
    approved: usize,
    findings: Vec<Finding>,
    changes: Vec<Change>,
    errors: Vec<Value>,
    warnings: Vec<Value>,
}

impl Report {
    fn record(
        &mut self,
        review: FileReview<'_>,
        book: &mut Book,
        mode: Mode,
        warn: Option<u32>,
    ) -> Result<()> {
        self.checked += 1;
        self.cached += usize::from(review.count.cached);
        let lines = review.count.code;
        let threshold = review.rule.threshold;
        if let Some(finding) = review.record(book, mode, &mut self.changes)? {
            self.findings.push(finding);
        } else if lines > threshold {
            self.approved += 1;
        } else if let Some(percent) = warn
            && u128::from(lines) * 100 >= u128::from(threshold) * u128::from(percent)
        {
            self.warnings
                .push(json!({"path":review.path,"lines":lines,"threshold":threshold}));
        }
        Ok(())
    }

    fn result(mut self, args: &CheckRequest, mode: Mode) -> Value {
        let total = self.findings.len();
        let status = if !self.errors.is_empty() {
            "incomplete"
        } else if total > 0 {
            "review_required"
        } else {
            "ok"
        };
        let summary = json!({"checked":self.checked,"cached":self.cached,"approved":self.approved,
            "review_required":total,"errors":self.errors.len(),"warnings":self.warnings.len(),"changes":self.changes.len()});
        let mut result =
            json!({"status":status,"read_only":mode == Mode::Preview,"summary":summary});
        if !args.summary_only {
            self.findings
                .sort_by_key(|row| std::cmp::Reverse(row.excess));
            let page: Vec<_> = self
                .findings
                .into_iter()
                .skip(args.offset)
                .take(args.limit)
                .collect();
            result["findings"] = json!(page);
            result["errors"] = json!(self.errors);
            result["changes"] = json!(self.changes);
            result["warnings"] = json!(self.warnings);
        }
        result
    }
}

pub(super) fn run(
    root: &Path,
    config: &Config,
    book: &mut Book,
    args: &CheckRequest,
    mode: Mode,
) -> Result<Value> {
    let mut selected = files::collect(root, &args.scope)?;
    let mut report = Report::default();
    for message in std::mem::take(&mut selected.errors) {
        report
            .errors
            .push(json!({"code":"selection_failed","message":message}));
    }
    if mode == Mode::Baseline {
        book.files
            .retain(|_, entry| entry.approved_by != "baseline");
        book.baseline_created = true;
    }
    let staged = matches!(args.scope, Scope::Staged);
    let moves = Renames::load(root, config, book, staged.then_some(&selected))?;
    let mut counter = Measurements::open(root, mode == Mode::Preview, staged || args.no_cache)?;
    for path in std::mem::take(&mut selected.paths) {
        let rule = match config.rule(&path) {
            Ok(Some(rule)) => rule,
            Ok(None) => continue,
            Err(error) => {
                report.errors.push(
                    json!({"path":path,"code":"invalid_path","message":format!("{error:#}")}),
                );
                continue;
            }
        };
        let measured = if staged {
            selected
                .staged_bytes(&path)
                .and_then(|bytes| counter.measure(&path, Some(&bytes)))
        } else {
            counter.measure(&path, None)
        };
        match measured {
            Ok(Some(count)) => {
                let review = moves.resolve(root, &path, &count, &rule)?;
                report.record(review, book, mode, config.warn_at_percent)?;
            }
            Ok(None) => (),
            Err(e) => report
                .errors
                .push(json!({"path":path,"code":"measurement_failed","message":format!("{e:#}")})),
        }
    }
    if matches!(args.scope, Scope::Project) && report.errors.is_empty() {
        let mut obsolete = Vec::new();
        for path in book.files.keys() {
            if !files::exists_exact(root, path)? {
                obsolete.push(path.clone())
            }
        }
        for path in obsolete {
            book.files.remove(&path);
            report.changes.push(Change::Removed {
                path,
                reason: "deleted",
            });
        }
    }
    Ok(report.result(args, mode))
}
