use crate::{
    features::{
        approvals::{Book, Entry, SizeLimit},
        files::Tree,
        size::{self, Measurements, Plan},
    },
    shared::{Config, DEFAULT_CONFIG, Rule, workspace::Source},
};
use anyhow::{Context, Result};
use serde::Serialize;

pub(super) const CONFIG: &str = ".sizecheck/config.toml";
pub(super) const APPROVALS: &str = ".sizecheck/approvals.toml";

pub(super) struct Policy {
    pub config: Config,
    book: Book,
}

impl Policy {
    pub fn load(tree: &mut Tree) -> Result<Self> {
        let config = text(tree, CONFIG)?;
        let config = Config::parse(
            config
                .as_deref()
                .unwrap_or(DEFAULT_CONFIG)
                .trim_start_matches('\u{feff}'),
        )
        .with_context(|| format!("Invalid '{CONFIG}' at {}", tree.commit))?;
        let book = text(tree, APPROVALS)?
            .as_deref()
            .map(Book::parse)
            .transpose()
            .with_context(|| format!("Invalid '{APPROVALS}' at {}", tree.commit))?
            .unwrap_or_default();
        Ok(Self { config, book })
    }

    fn select<'a>(&'a self, tree: &mut Tree, path: &'a str) -> Result<Selection<'a>> {
        let plan = if tree.ignored(path)? {
            None
        } else {
            size::plan(&self.config, path)?
        };
        Ok(Selection {
            plan,
            entry: self.book.files.get(path),
        })
    }
}

fn text(tree: &mut Tree, path: &str) -> Result<Option<String>> {
    if !tree.entries().contains_key(path) {
        return Ok(None);
    }
    let bytes = tree.read(path, None)?;
    Ok(Some(String::from_utf8(bytes).with_context(|| {
        format!("'{path}' at {} is not valid UTF-8", tree.commit)
    })?))
}

#[derive(Clone)]
struct Selection<'a> {
    plan: Option<Plan<'a>>,
    entry: Option<&'a Entry>,
}

impl Selection<'_> {
    fn rule(&self) -> Option<&Rule> {
        self.plan.as_ref().map(|plan| &plan.rule)
    }

    fn assess(&self, lines: Option<u64>) -> Option<Assessment> {
        let lines = lines?;
        let rule = self.rule()?;
        let limits = SizeLimit::new(rule.threshold, self.entry);
        Some(Assessment {
            lines,
            excess: lines.saturating_sub(limits.limit),
            limits,
        })
    }
}

#[derive(Serialize)]
pub(super) struct Assessment {
    pub lines: u64,
    pub excess: u64,
    #[serde(flatten)]
    limits: SizeLimit,
}

pub(super) struct Evaluation {
    pub before: Option<Assessment>,
    pub under_base_policy: Option<Assessment>,
    pub after: Option<Assessment>,
    pub added: bool,
    pub deleted: bool,
    pub effects: Vec<&'static str>,
    pub approval: Option<ApprovalChange>,
}

#[derive(Serialize)]
pub(super) struct ApprovalChange {
    before: Option<Entry>,
    after: Option<Entry>,
}

fn count(tree: &mut Tree, plan: Option<&Plan<'_>>) -> Result<Option<u64>> {
    let Some(plan) = plan else { return Ok(None) };
    Ok(Measurements::uncached()
        .inspect(tree, plan.clone())
        .with_context(|| format!("Cannot measure source at {}", tree.commit))?
        .map(|inspection| inspection.count.code))
}

pub(super) fn evaluate(
    original: &mut Tree,
    old: &Policy,
    from: &str,
    target: &mut Tree,
    new: &Policy,
    path: &str,
) -> Result<Option<Evaluation>> {
    let added = !original.entries().contains_key(from);
    let deleted = !target.entries().contains_key(path);
    let same = from == path && original.entries().get(from) == target.entries().get(path);
    let before = old.select(original, from)?;
    if deleted {
        let lines = count(original, before.plan.as_ref())?;
        return Ok(before.assess(lines).map(|assessment| Evaluation {
            before: Some(assessment),
            under_base_policy: None,
            after: None,
            added,
            deleted,
            effects: vec![],
            approval: None,
        }));
    }
    let mut previous = if from == path {
        before.clone()
    } else {
        old.select(original, path)?
    };
    let current = new.select(target, path)?;
    // A committed move of the same approval under the same rule is not a new grant.
    if from != path
        && previous.entry.is_none()
        && before.entry == current.entry
        && before.rule() == previous.rule()
    {
        previous.entry = before.entry;
    }
    let mut effects = Vec::new();
    match (previous.rule(), current.rule()) {
        (Some(_), None) => effects.push("ignored"),
        (None, Some(_)) => effects.push("included"),
        (Some(a), Some(b)) if a.threshold != b.threshold => effects.push("threshold_changed"),
        _ => {}
    }
    let approval = (previous.entry != current.entry).then(|| {
        effects.push(match (previous.entry, current.entry) {
            (None, _) => "approval_added",
            (_, None) => "approval_removed",
            _ => "approval_changed",
        });
        ApprovalChange {
            before: previous.entry.cloned(),
            after: current.entry.cloned(),
        }
    });
    if same && effects.is_empty() {
        return Ok(None);
    }
    // Both policies measure the same target blob in the same language.
    let lines = count(target, previous.plan.as_ref().or(current.plan.as_ref()))?;
    let old_lines = if same {
        lines
    } else if added {
        None
    } else {
        count(original, before.plan.as_ref())?
    };
    if old_lines.is_none() && lines.is_none() {
        return Ok(None);
    }
    Ok(Some(Evaluation {
        before: before.assess(old_lines),
        under_base_policy: previous.assess(lines),
        after: current.assess(lines),
        added,
        deleted,
        effects,
        approval,
    }))
}
