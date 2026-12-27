use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Deserializer, de::Error};

use crate::features::files::Scope;

pub(super) enum Request {
    Check(CheckRequest),
    Diff(DiffRequest),
    Explain {
        path: String,
    },
    Budget {
        path: String,
    },
    Approve(ApprovalRequest),
    Revoke {
        path: String,
    },
    ListApprovals(ListRequest),
    Doctor,
    Profiles,
    Init {
        profile: Option<String>,
        codex: bool,
        confirmed: bool,
    },
    Baseline {
        replace: bool,
        confirmed: bool,
    },
    Setup {
        global: bool,
        dry_run: bool,
        confirmed: bool,
    },
    Unsetup {
        global: bool,
    },
}

pub(super) struct DiffRequest {
    pub base: String,
    pub target: DiffTarget,
    pub growth: bool,
}

pub(super) enum DiffTarget {
    MergeBase(String),
    Exact(String),
    Staged,
    Worktree,
}

impl DiffRequest {
    pub fn new(
        base: Option<String>,
        target: Option<String>,
        exact: bool,
        staged: bool,
        worktree: bool,
        growth: bool,
    ) -> Result<Self> {
        ensure!(
            base.as_ref().is_none_or(|value| !value.trim().is_empty()),
            "Provide a nonempty 'base'."
        );
        ensure!(
            target.as_ref().is_none_or(|value| !value.trim().is_empty()),
            "Provide a nonempty 'target'."
        );
        ensure!(
            !(staged && worktree),
            "Choose either 'staged' or 'worktree'."
        );
        let local = staged || worktree;
        ensure!(
            !local || (!exact && target.is_none()),
            "Use 'target' and 'exact' only for comparisons between commits."
        );
        let base = if local {
            base.unwrap_or_else(|| "HEAD".into())
        } else {
            base.context("Provide a 'base' revision for a comparison between commits.")?
        };
        let target = match (staged, worktree, exact) {
            (true, _, _) => DiffTarget::Staged,
            (_, true, _) => DiffTarget::Worktree,
            (_, _, true) => DiffTarget::Exact(target.unwrap_or_else(|| "HEAD".into())),
            _ => DiffTarget::MergeBase(target.unwrap_or_else(|| "HEAD".into())),
        };
        Ok(Self {
            base,
            target,
            growth,
        })
    }
}

pub(super) struct CheckRequest {
    pub scope: Scope,
    pub read_only: bool,
    pub no_cache: bool,
    pub limit: usize,
    pub offset: usize,
    pub summary_only: bool,
}

impl Default for CheckRequest {
    fn default() -> Self {
        Self {
            scope: Scope::Project,
            read_only: false,
            no_cache: false,
            limit: 20,
            offset: 0,
            summary_only: false,
        }
    }
}

pub(super) fn path_scope(paths: Vec<String>) -> Result<Scope> {
    ensure!(
        !paths.is_empty() && paths.iter().all(|path| !path.trim().is_empty()),
        "Provide nonempty paths for the paths scope."
    );
    Ok(Scope::Paths(paths))
}

pub(super) enum ApprovalRequest {
    Path { path: String, reason: String },
    Review(ReviewRequest),
    Batch(Vec<ApprovalItem>),
}

pub(super) enum ApprovalItem {
    Review(ReviewRequest),
    Invalid {
        review_id: Option<String>,
        message: String,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReviewRequest {
    #[serde(deserialize_with = "nonblank")]
    pub review_id: String,
    #[serde(deserialize_with = "nonblank")]
    pub reason: String,
}

impl ReviewRequest {
    pub fn from_item(item: serde_json::Value) -> Result<Self> {
        ensure!(
            item.is_object(),
            "Each review must be an object with review_id and reason."
        );
        Ok(serde_json::from_value(item)?)
    }
}

pub(super) struct ListRequest {
    pub origin: Option<String>,
    pub min_lines: Option<u64>,
    pub max_lines: Option<u64>,
}

impl ListRequest {
    pub fn new(
        origin: Option<String>,
        min_lines: Option<u64>,
        max_lines: Option<u64>,
    ) -> Result<Self> {
        if let Some(origin) = &origin {
            ensure!(
                matches!(origin.as_str(), "agent" | "human" | "baseline"),
                "Unknown approval origin '{origin}'. Use agent, human or baseline."
            );
        }
        ensure!(
            min_lines.zip(max_lines).is_none_or(|(min, max)| min <= max),
            "min_lines must not exceed max_lines."
        );
        Ok(Self {
            origin,
            min_lines,
            max_lines,
        })
    }
}

pub(super) fn nonblank<'de, D: Deserializer<'de>>(input: D) -> Result<String, D::Error> {
    let value = String::deserialize(input)?;
    if value.trim().is_empty() {
        return Err(D::Error::custom("expected a nonempty string"));
    }
    Ok(value)
}
