use super::{request::CheckRequest, review::Renames};
use crate::{
    features::{
        approvals::{Book, Change, Finding, Mode, Outcome, Warning},
        files::{self, Scope},
        size,
    },
    shared::Config,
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
    warnings: Vec<Warning>,
}

impl Report {
    fn record(&mut self, cached: bool, outcome: Outcome) {
        self.checked += 1;
        self.cached += usize::from(cached);
        match outcome {
            Outcome::WithinThreshold => (),
            Outcome::Approved => self.approved += 1,
            Outcome::Warning(warning) => self.warnings.push(warning),
            Outcome::ReviewRequired(finding) => self.findings.push(finding),
        }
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
    let mut selected = files::collect(root, &args.scope, config)?;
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
    let mut counter = if staged {
        size::Measurements::uncached()
    } else {
        size::Measurements::open(
            root,
            mode == Mode::Preview,
            args.no_cache,
            selected.worktree_head.take(),
        )?
    };
    let paths = std::mem::take(&mut selected.paths);
    let mut source = selected.into_source(root);
    for path in &paths {
        let plan = match size::plan(config, path) {
            Ok(Some(plan)) => plan,
            Ok(None) => continue,
            Err(error) => {
                report.errors.push(
                    json!({"path":path,"code":"invalid_path","message":format!("{error:#}")}),
                );
                continue;
            }
        };
        match counter.inspect(source.as_mut(), plan) {
            Ok(Some(file)) => {
                let review = moves.resolve(source.as_ref(), file.evidence())?;
                let outcome = review.record(
                    book,
                    mode,
                    &mut report.changes,
                    config.warn_at_percent(path),
                )?;
                report.record(file.count.cached, outcome);
            }
            Ok(None) => (),
            Err(e) => report
                .errors
                .push(json!({"path":path,"code":"measurement_failed","message":format!("{e:#}")})),
        }
    }
    let complete_project = matches!(args.scope, Scope::Project) && report.errors.is_empty();
    if complete_project {
        let mut obsolete = Vec::new();
        for path in book.files.keys() {
            if !source.exists(path)? {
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
    counter.finish(complete_project.then_some(&paths))?;
    Ok(report.result(args, mode))
}
