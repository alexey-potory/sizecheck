use super::request::{ApprovalItem, ApprovalRequest, ListRequest, ReviewRequest};
use crate::{
    features::{
        approvals::{Book, FileReview, SizeLimit},
        files, size,
    },
    shared::{
        Config, SizeEvidence,
        workspace::{Source, Worktree},
    },
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{collections::HashMap, path::Path};

#[derive(Default)]
pub(super) struct Renames {
    sources: HashMap<String, (String, String)>,
}

impl Renames {
    pub fn load(
        root: &Path,
        config: &Config,
        book: &Book,
        index: Option<&files::Selection>,
    ) -> Result<Self> {
        let worktree = Worktree::new(root);
        if book.files.is_empty()
            || (index.is_none()
                && book
                    .files
                    .keys()
                    .all(|path| worktree.exists(path).unwrap_or(true)))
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
                && size::plan(config, &from)?.map(|p| p.rule)
                    == size::plan(config, &to)?.map(|p| p.rule)
            {
                sources.insert(to, (from, hash));
            }
        }
        Ok(Self { sources })
    }

    pub fn resolve<'a>(
        &'a self,
        source: &dyn Source,
        evidence: SizeEvidence<'a>,
    ) -> Result<FileReview<'a>> {
        let renamed_from = match self.sources.get(evidence.path) {
            Some((from, hash)) if hash == evidence.hash && !source.exists(from)? => {
                Some(from.as_str())
            }
            _ => None,
        };
        Ok(FileReview {
            evidence,
            renamed_from,
        })
    }
}

struct Inspector<'a> {
    root: &'a Path,
    config: &'a Config,
    counter: size::Measurements,
    source: Worktree<'a>,
    renames: Renames,
}

impl<'a> Inspector<'a> {
    fn new(root: &'a Path, config: &'a Config, book: &Book) -> Result<Self> {
        Ok(Self {
            root,
            config,
            counter: size::Measurements::open(root, true, true, files::worktree_head(root))?,
            source: Worktree::new(root),
            renames: Renames::load(root, config, book, None)?,
        })
    }

    fn inspect<'p>(&mut self, path: &'p str) -> Result<Option<size::Inspection<'p>>> {
        if files::gitignored(self.root, path)? {
            return Ok(None);
        }
        let Some(plan) = size::plan(self.config, path)? else {
            return Ok(None);
        };
        self.counter.inspect(&mut self.source, plan)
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
        let Some(file) = self.inspect(&path)? else {
            return invalid();
        };
        let review = self.renames.resolve(&self.source, file.evidence())?;
        let Some(finding) = review.finding(book) else {
            return invalid();
        };
        if token.is_some_and(|id| id != finding.review_id) {
            return invalid();
        }
        review.approve(book, origin, reason)?;
        Ok(json!({"status":"ok","path":path,"ceiling":file.count.code}))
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

fn inspect_file(
    root: &Path,
    config: &Config,
    book: &Book,
    input: &str,
    report: impl FnOnce(&size::Inspection<'_>, FileReview<'_>) -> Value,
) -> Result<Value> {
    let path = files::explicit_path(root, input)?;
    ensure!(
        !path.is_empty() && root.join(&path).is_file(),
        "Cannot find file '{path}'."
    );
    let mut inspector = Inspector::new(root, config, book)?;
    let Some(file) = inspector.inspect(&path)? else {
        let exclusion = if files::gitignored(root, &path)? {
            json!({"source":"workspace"})
        } else if let Some(exclusion) = config.exclusion(&path) {
            json!({"source":"ignore","profile":exclusion.profile,"pattern":exclusion.pattern})
        } else {
            json!({"source":"file_type"})
        };
        return Ok(json!({
            "path":path,"status":"ignored","profile":config.profile(&path),"exclusion":exclusion
        }));
    };
    let review = inspector
        .renames
        .resolve(&inspector.source, file.evidence())?;
    Ok(report(&file, review))
}

pub(super) fn explain(root: &Path, config: &Config, book: &Book, input: &str) -> Result<Value> {
    inspect_file(root, config, book, input, |file, review| {
        let path = review.evidence.path;
        let count = &file.count;
        let finding = review.finding(book);
        json!({
            "status": if finding.is_some() { "review_required" } else { "ok" },
            "reason": finding.as_ref().map(|f| f.reason), "path":path, "language":count.language,
            "lines":{"total":count.code+count.comments+count.blank,"code":count.code,
                     "comments":count.comments,"blank":count.blank},
            "profile":config.profile(path), "warn_at_percent":config.warn_at_percent(path),
            "rule":file.rule, "approval":review.entry(book),
            "excess":finding.as_ref().map_or(0, |f| f.excess),
            "review_id":finding.map(|f| f.review_id)
        })
    })
}

pub(super) fn budget(root: &Path, config: &Config, book: &Book, input: &str) -> Result<Value> {
    let mut result = inspect_file(root, config, book, input, |file, review| {
        let lines = file.count.code;
        let threshold = file.rule.threshold;
        let SizeLimit { ceiling, limit, .. } = SizeLimit::new(threshold, review.entry(book));
        json!({
            "status": if lines > limit { "review_required" } else { "ok" },
            "path":review.evidence.path, "lines":lines, "threshold":threshold,
            "ceiling":ceiling, "limit":limit, "remaining":limit.saturating_sub(lines),
            "excess":lines.saturating_sub(limit)
        })
    })?;
    result["read_only"] = json!(true);
    Ok(result)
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
            && let Some(file) = inspector.inspect(&path)?
            && let Some(from) = inspector
                .renames
                .resolve(&inspector.source, file.evidence())?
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
    let mut counter = size::Measurements::open(root, true, false, files::worktree_head(root))?;
    let mut source = Worktree::new(root);
    for (path, item) in &book.files {
        if args.origin.as_ref().is_some_and(|o| o != &item.approved_by) {
            continue;
        }
        let current = if let Some(plan) = size::plan(config, path)?
            && !files::gitignored(root, path)?
        {
            match counter.inspect(&mut source, plan) {
                Ok(m) => m.map(|m| m.count.code),
                Err(e) => {
                    errors.push(json!({"path":path,"message":format!("{e:#}")}));
                    None
                }
            }
        } else {
            None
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
