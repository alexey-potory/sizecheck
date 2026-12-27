use super::request::{ApprovalItem, ApprovalRequest, ListRequest, ReviewRequest};
use crate::{
    features::{
        approvals::{Book, FileReview},
        files,
    },
    shared::{Config, Measurement, Measurements, Rule},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{collections::HashMap, path::Path};

#[derive(Default)]
pub(super) struct Renames {
    sources: HashMap<String, (String, String)>,
    staged: bool,
}

impl Renames {
    pub fn load(
        root: &Path,
        config: &Config,
        book: &Book,
        index: Option<&files::Selection>,
    ) -> Result<Self> {
        if book.files.is_empty()
            || (index.is_none()
                && book
                    .files
                    .keys()
                    .all(|path| files::exists_exact(root, path).unwrap_or(true)))
        {
            return Ok(Self::default());
        }
        let candidates = match index {
            Some(selection) => selection.staged_renames(),
            None => files::working_renames(root, |path| book.files.contains_key(path)),
        };
        // History is optional. Unverifiable renames never inherit an exception.
        let Ok(candidates) = candidates else {
            return Ok(Self::default());
        };
        let mut sources = HashMap::new();
        for (from, to, hash) in candidates {
            if book.files.contains_key(&from)
                && !book.files.contains_key(&to)
                && config.rule(&from)? == config.rule(&to)?
            {
                sources.insert(to, (from, hash));
            }
        }
        Ok(Self {
            sources,
            staged: index.is_some(),
        })
    }

    pub fn resolve<'a>(
        &'a self,
        root: &Path,
        path: &'a str,
        count: &'a Measurement,
        rule: &'a Rule,
    ) -> Result<FileReview<'a>> {
        let renamed_from = match self.sources.get(path) {
            Some((from, hash))
                if *hash == count.hash && (self.staged || !files::exists_exact(root, from)?) =>
            {
                Some(from.as_str())
            }
            _ => None,
        };
        Ok(FileReview {
            path,
            renamed_from,
            count,
            rule,
        })
    }
}

struct Inspector<'a> {
    root: &'a Path,
    config: &'a Config,
    counter: Measurements,
    renames: Renames,
}

impl<'a> Inspector<'a> {
    fn new(root: &'a Path, config: &'a Config, book: &Book) -> Result<Self> {
        Ok(Self {
            root,
            config,
            counter: Measurements::open(root, true, true)?,
            renames: Renames::load(root, config, book, None)?,
        })
    }

    fn inspect(&mut self, path: &str) -> Result<Option<(Rule, Measurement)>> {
        if files::gitignored(self.root, path)? {
            return Ok(None);
        }
        let Some(rule) = self.config.rule(path)? else {
            return Ok(None);
        };
        Ok(self.counter.measure(path, None)?.map(|count| (rule, count)))
    }

    fn approve_one(
        &mut self,
        book: &mut Book,
        input: &str,
        token: Option<&str>,
        reason: &str,
        origin: &str,
    ) -> Result<Value> {
        let path = files::explicit_path(self.root, input)?;
        let invalid = || {
            if token.is_none() {
                bail!("No pending size review for '{path}'. Check the file first.");
            }
            Ok(
                json!({"status":"stale_review","path":path,"message":"The file, rule or exception changed. Run check again."}),
            )
        };
        if !self.root.join(&path).is_file() {
            return invalid();
        }
        let Some((rule, count)) = self.inspect(&path)? else {
            return invalid();
        };
        let review = self.renames.resolve(self.root, &path, &count, &rule)?;
        let Some(finding) = review.finding(book) else {
            return invalid();
        };
        if token.is_some_and(|id| id != finding.review_id) {
            return invalid();
        }
        review.approve(book, origin, reason)?;
        Ok(json!({"status":"ok","path":path,"ceiling":count.code}))
    }

    fn approve_review(
        &mut self,
        book: &mut Book,
        request: &ReviewRequest,
        origin: &str,
    ) -> Result<Value> {
        let token = &request.review_id;
        let (_, path) = token
            .split_once(':')
            .context("Invalid review_id. Run check again.")?;
        self.approve_one(book, path, Some(token), &request.reason, origin)
    }
}

pub(super) fn explain(root: &Path, config: &Config, book: &Book, input: &str) -> Result<Value> {
    let path = files::explicit_path(root, input)?;
    ensure!(
        !path.is_empty() && root.join(&path).is_file(),
        "Cannot find file '{path}'."
    );
    let mut inspector = Inspector::new(root, config, book)?;
    let Some((rule, count)) = inspector.inspect(&path)? else {
        return Ok(json!({"path":path,"status":"ignored"}));
    };
    let review = inspector.renames.resolve(root, &path, &count, &rule)?;
    let finding = review.finding(book);
    Ok(json!({
        "status": if finding.is_some() { "review_required" } else { "ok" },
        "reason": finding.as_ref().map(|f| f.reason), "path":path, "language":count.language,
        "lines":{"total":count.code+count.comments+count.blank,"code":count.code,
                 "comments":count.comments,"blank":count.blank},
        "rule":rule, "approval":review.entry(book),
        "excess":finding.as_ref().map_or(0, |f| f.excess),
        "review_id":finding.map(|f| f.review_id)
    }))
}

pub(super) fn approve(
    root: &Path,
    config: &Config,
    book: &mut Book,
    request: &ApprovalRequest,
    origin: &str,
) -> Result<Value> {
    let mut inspector = Inspector::new(root, config, book)?;
    let batch = match request {
        ApprovalRequest::Path { path, reason } => {
            return inspector.approve_one(book, path, None, reason, origin);
        }
        ApprovalRequest::Review(item) => return inspector.approve_review(book, item, origin),
        ApprovalRequest::Batch(batch) => batch,
    };
    let results: Vec<_> = batch.iter().map(|item| match item {
        ApprovalItem::Review(item) => inspector.approve_review(book, item, origin).unwrap_or_else(|e|
            json!({"status":"error","message":format!("{e:#}"),"review_id":item.review_id})),
        ApprovalItem::Invalid { review_id, message } => json!({"status":"error","message":message,"review_id":review_id}),
    }).collect();
    let incomplete = results.iter().any(|r| r["status"] != "ok");
    Ok(json!({"status":if incomplete{"incomplete"}else{"ok"},"results":results}))
}

pub(super) fn revoke(root: &Path, config: &Config, book: &mut Book, input: &str) -> Result<Value> {
    let stored = files::safe_path(root, input)?;
    let path = files::explicit_path(root, input)?;
    let mut removed = book.files.remove(&stored).is_some() || book.files.remove(&path).is_some();
    if !removed && root.join(&path).is_file() {
        let mut inspector = Inspector::new(root, config, book)?;
        if inspector.renames.sources.contains_key(&path)
            && let Some((rule, count)) = inspector.inspect(&path)?
            && let Some(from) = inspector
                .renames
                .resolve(root, &path, &count, &rule)?
                .renamed_from
        {
            removed = book.files.remove(from).is_some();
        }
    }
    Ok(json!({"status":"ok","path":path,"revoked":removed}))
}

pub(super) fn list(root: &Path, config: &Config, book: &Book, args: &ListRequest) -> Result<Value> {
    let min = args.min_lines.unwrap_or_default();
    let max = args.max_lines.unwrap_or(u64::MAX);
    let mut rows = Vec::new();
    let mut errors = Vec::new();
    let mut counter = Measurements::open(root, true, false)?;
    for (path, item) in &book.files {
        if args.origin.as_ref().is_some_and(|o| o != &item.approved_by) {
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
