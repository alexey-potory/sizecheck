use super::{flag, review};
use crate::{
    features::{
        approvals::{Book, Entry},
        files,
    },
    shared::{Config, Measurement, Measurements, Rule},
};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

#[derive(Default)]
struct Report {
    checked: usize,
    cached: usize,
    approved: usize,
    findings: Vec<Value>,
    changes: Vec<Value>,
    errors: Vec<Value>,
    warnings: Vec<Value>,
}

impl Report {
    fn record(
        &mut self,
        path: &str,
        count: &Measurement,
        rule: &Rule,
        book: &mut Book,
        baseline: bool,
        warn: Option<u32>,
    ) -> Result<()> {
        self.checked += 1;
        self.cached += usize::from(count.cached);
        let lines = count.code;
        let threshold = rule.threshold;
        if lines <= threshold {
            if book.files.remove(path).is_some() {
                self.changes
                    .push(json!({"path":path,"action":"removed","reason":"within_threshold"}));
            }
            if let Some(percent) = warn
                && u128::from(lines) * 100 >= u128::from(threshold) * u128::from(percent)
            {
                self.warnings
                    .push(json!({"path":path,"lines":lines,"threshold":threshold}));
            }
            return Ok(());
        }
        if baseline && !book.files.contains_key(path) {
            book.files.insert(
                path.into(),
                Entry::new(
                    lines,
                    threshold,
                    "baseline",
                    "Initial project size, pending review.",
                )?,
            );
            self.changes
                .push(json!({"path":path,"action":"baseline","ceiling":lines}));
        }
        let entry = book.files.get(path);
        if let Some(reason) = review::reason(count, rule, entry) {
            let ceiling = entry
                .filter(|e| threshold >= e.threshold)
                .map(|e| e.ceiling);
            let excess = lines - ceiling.unwrap_or_default().max(threshold);
            self.findings.push(json!({
                "path":path, "lines":lines, "previous_lines":count.previous,
                "threshold":threshold,"ceiling":ceiling,"excess":excess,"reason":reason,
                "review_id":review::id(path,count,rule,entry)
            }));
        } else if let Some(item) = book.files.get_mut(path) {
            self.approved += 1;
            if lines < item.ceiling {
                self.changes.push(json!({"path":path,"action":"lowered","previous_ceiling":item.ceiling,"ceiling":lines}));
                item.ceiling = lines;
            }
        }
        Ok(())
    }

    fn result(mut self, args: &Value, read_only: bool) -> Value {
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
        self.findings
            .sort_by_key(|row| std::cmp::Reverse(row["excess"].as_u64()));
        let limit = args["limit"].as_u64().unwrap_or(20) as usize;
        let offset = args["offset"].as_u64().unwrap_or(0) as usize;
        let page: Vec<_> = self.findings.into_iter().skip(offset).take(limit).collect();
        let mut result = json!({"status":status,"read_only":read_only,"summary":summary});
        if !flag(args, "summary_only") {
            result["findings"] = json!(page);
            result["errors"] = json!(self.errors);
            result["changes"] = json!(self.changes);
            result["warnings"] = json!(self.warnings);
        }
        result
    }
}

fn candidates(
    root: &Path,
    book: &Book,
    config: &Config,
    staged: bool,
) -> Result<BTreeMap<String, (String, String)>> {
    let mut moves = BTreeMap::new();
    if staged
        || !book
            .files
            .keys()
            .any(|name| root.join(name).try_exists().ok() == Some(false))
    {
        return Ok(moves);
    }
    for (from, to, hash) in files::renames(root)? {
        if book.files.contains_key(&from)
            && !book.files.contains_key(&to)
            && config.rule(&from)? == config.rule(&to)?
            && !files::gitignored(root, &from)?
        {
            moves.insert(to, (from, hash));
        }
    }
    Ok(moves)
}

pub fn run(
    root: &Path,
    config: &Config,
    book: &mut Book,
    args: &Value,
    read_only: bool,
    baseline: bool,
) -> Result<Value> {
    let scope = args["scope"].as_str().unwrap_or("project");
    let staged = scope == "staged";
    let paths: Vec<String> = if args["paths"].is_null() {
        vec![]
    } else {
        serde_json::from_value(args["paths"].clone())?
    };
    ensure!(
        scope != "paths" || !paths.is_empty(),
        "Provide paths for the paths scope."
    );
    ensure!(
        scope == "paths" || paths.is_empty(),
        "Use the paths scope to select specific files."
    );
    let selected = files::collect(root, scope, &paths)?;
    let mut report = Report::default();
    for message in selected.errors {
        report
            .errors
            .push(json!({"code":"selection_failed","message":message}));
    }
    if baseline {
        book.files
            .retain(|_, entry| entry.approved_by != "baseline");
        book.baseline_created = true;
    }
    let moves = candidates(root, book, config, staged)?;
    let mut counter = Measurements::open(root, read_only, staged || flag(args, "no_cache"))?;
    for path in selected.paths {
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
            files::staged_bytes(root, &path).and_then(|bytes| counter.measure(&path, Some(&bytes)))
        } else {
            counter.measure(&path, None)
        };
        match measured {
            Ok(Some(count)) => {
                if let Some((from, hash)) = moves.get(&path)
                    && *hash == count.hash
                    && !root.join(from).try_exists()?
                    && let Some(entry) = book.files.remove(from)
                {
                    book.files.insert(path.clone(), entry);
                    report
                        .changes
                        .push(json!({"action":"renamed","from":from,"path":path}));
                }
                report.record(&path, &count, &rule, book, baseline, config.warn_at_percent)?;
            }
            Ok(None) => (),
            Err(e) => report
                .errors
                .push(json!({"path":path,"code":"measurement_failed","message":format!("{e:#}")})),
        }
    }
    if scope == "project" && report.errors.is_empty() {
        let mut obsolete = Vec::new();
        for path in book.files.keys() {
            if !root.join(path).try_exists()? {
                obsolete.push(path.clone())
            }
        }
        for path in obsolete {
            book.files.remove(&path);
            report
                .changes
                .push(json!({"path":path,"action":"removed","reason":"deleted"}));
        }
    }
    Ok(report.result(args, read_only))
}
