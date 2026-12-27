use super::required;
use crate::{
    features::{
        approvals::{Book, Entry},
        files,
    },
    shared::{Config, Measurement, Measurements, Rule},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::path::Path;

pub fn reason(count: &Measurement, rule: &Rule, entry: Option<&Entry>) -> Option<&'static str> {
    if count.code <= rule.threshold {
        return None;
    }
    match entry {
        Some(e) if e.covers(count.code, rule.threshold) => None,
        Some(e) if e.threshold > rule.threshold => Some("threshold_tightened"),
        Some(e) if e.ceiling <= rule.threshold => Some("above_threshold"),
        Some(_) => Some("ceiling_exceeded"),
        None if count.previous.is_some_and(|n| n <= rule.threshold) => Some("threshold_crossed"),
        None => Some("above_threshold"),
    }
}

// Stateless review IDs work across CLI invocations and survive a cache reset.
pub fn id(path: &str, count: &Measurement, rule: &Rule, entry: Option<&Entry>) -> String {
    let snapshot = json!([path, count.hash, count.code, rule, entry]);
    let hash = blake3::hash(snapshot.to_string().as_bytes());
    format!("{hash}:{path}")
}

fn inspect(root: &Path, config: &Config, path: &str) -> Result<Option<(Rule, Measurement)>> {
    ensure!(
        !path.is_empty() && root.join(path).is_file(),
        "Cannot find file '{path}'."
    );
    if files::gitignored(root, path)? {
        return Ok(None);
    }
    let Some(rule) = config.rule(path)? else {
        return Ok(None);
    };
    let mut counter = Measurements::open(root, true, true)?;
    Ok(counter.measure(path, None)?.map(|count| (rule, count)))
}

pub fn explain(root: &Path, config: &Config, book: &Book, input: &str) -> Result<Value> {
    let path = files::explicit_path(root, input)?;
    let Some((rule, count)) = inspect(root, config, &path)? else {
        return Ok(json!({"path":path,"status":"ignored"}));
    };
    let entry = book.files.get(&path);
    let issue = reason(&count, &rule, entry);
    let limit = entry
        .filter(|e| rule.threshold >= e.threshold)
        .map_or(rule.threshold, |e| e.ceiling.max(rule.threshold));
    Ok(
        json!({"status":if issue.is_some(){"review_required"}else{"ok"},
        "reason":issue,"path":path,"language":count.language,
        "lines":{"total":count.code+count.comments+count.blank,"code":count.code,
                 "comments":count.comments,"blank":count.blank},
        "rule":rule,"approval":entry,"excess":count.code.saturating_sub(limit),
        "review_id":issue.map(|_|id(&path,&count,&rule,entry))}),
    )
}

fn approve_one(
    root: &Path,
    config: &Config,
    book: &mut Book,
    args: &Value,
    mcp: bool,
) -> Result<Value> {
    let token = required(args, "review_id")?;
    let justification = required(args, "reason")?;
    let (_, input) = token
        .split_once(':')
        .context("Invalid review_id. Run check again.")?;
    let path = files::explicit_path(root, input)?;
    let stale = json!({"status":"stale_review","path":path,"message":"The file, rule or exception changed. Run check again."});
    if !root.join(&path).try_exists()? {
        return Ok(stale);
    }
    let Some((rule, count)) = inspect(root, config, &path)? else {
        return Ok(stale);
    };
    let entry = book.files.get(&path);
    if reason(&count, &rule, entry).is_none() || token != id(&path, &count, &rule, entry) {
        return Ok(stale);
    }
    let origin = if mcp { "agent" } else { "human" };
    book.files.insert(
        path.clone(),
        Entry::new(count.code, rule.threshold, origin, justification)?,
    );
    Ok(json!({"status":"ok","path":path,"ceiling":count.code}))
}

pub fn approve(
    root: &Path,
    config: &Config,
    book: &mut Book,
    args: &Value,
    mcp: bool,
) -> Result<Value> {
    if args["reviews"].is_null() {
        return approve_one(root, config, book, args, mcp);
    }
    let batch = args["reviews"]
        .as_array()
        .context("Provide an array of reviews.")?;
    ensure!(!batch.is_empty(), "Provide at least one review.");
    let results: Vec<_> = batch
        .iter()
        .map(|request| {
            approve_one(root,config,book,request,mcp).unwrap_or_else(|e|
            json!({"status":"error","message":format!("{e:#}"),"review_id":request["review_id"]}))
        })
        .collect();
    let incomplete = results.iter().any(|r| r["status"] != "ok");
    Ok(json!({"status":if incomplete{"incomplete"}else{"ok"},"results":results}))
}

pub fn list(root: &Path, config: &Config, book: &Book, args: &Value) -> Result<Value> {
    let min = args["min_lines"].as_u64().unwrap_or_default();
    let max = args["max_lines"].as_u64().unwrap_or(u64::MAX);
    ensure!(min <= max, "min_lines must not exceed max_lines.");
    let mut rows = Vec::new();
    let mut errors = Vec::new();
    let mut counter = Measurements::open(root, true, false)?;
    for (path, item) in &book.files {
        if args["origin"]
            .as_str()
            .is_some_and(|o| o != item.approved_by)
        {
            continue;
        }
        let current = if config.rule(path)?.is_none() || files::gitignored(root, path)? {
            None
        } else {
            match counter.measure(path, None) {
                Ok(m) => m.map(|m| m.code),
                Err(e) => {
                    errors.push(json!({"path":path,"message":format!("{e:#}")}));
                    None
                }
            }
        };
        if current.is_some_and(|n| !(min..=max).contains(&n)) {
            continue;
        }
        rows.push(json!({"path":path,"lines":current,"ceiling":item.ceiling,"origin":item.approved_by,"approval":item}));
    }
    Ok(
        json!({"status":if errors.is_empty(){"ok"}else{"incomplete"},"approvals":rows,"errors":errors}),
    )
}
