use anyhow::{Result, bail, ensure};
use rmcp::model::JsonObject;
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    app::request::{
        ApprovalItem, ApprovalRequest, CheckRequest, DiffRequest, ListRequest, Request,
        ReviewRequest, nonblank, path_scope,
    },
    features::files::Scope,
};

#[derive(Clone, Copy)]
pub(super) enum ToolName {
    Check,
    Diff,
    Explain,
    Budget,
    ListApprovals,
    Doctor,
    Approve,
    Revoke,
}

impl ToolName {
    pub const ALL: [Self; 8] = [
        Self::Check,
        Self::Diff,
        Self::Explain,
        Self::Budget,
        Self::ListApprovals,
        Self::Doctor,
        Self::Approve,
        Self::Revoke,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Diff => "diff",
            Self::Explain => "explain",
            Self::Budget => "budget",
            Self::ListApprovals => "list_approvals",
            Self::Doctor => "doctor",
            Self::Approve => "approve",
            Self::Revoke => "revoke",
        }
    }

    pub fn writes_approval(self) -> bool {
        matches!(self, Self::Approve | Self::Revoke)
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tool| tool.as_str() == name)
    }

    pub fn request(self, arguments: JsonObject) -> Result<Request> {
        let is_batch = arguments.contains_key("reviews");
        let args = Value::Object(arguments);
        Ok(match self {
            Self::Check => Request::Check(decode::<CheckInput>(args)?.try_into()?),
            Self::Diff => {
                let diff: DiffInput = decode(args)?;
                Request::Diff(DiffRequest::new(
                    diff.base,
                    diff.target,
                    diff.exact,
                    diff.staged,
                    diff.worktree,
                    diff.growth,
                )?)
            }
            Self::Explain => Request::Explain {
                path: decode::<PathInput>(args)?.path,
            },
            Self::Budget => Request::Budget {
                path: decode::<PathInput>(args)?.path,
            },
            Self::ListApprovals => {
                let list: ListInput = decode(args)?;
                Request::ListApprovals(ListRequest::new(
                    list.origin,
                    list.min_lines,
                    list.max_lines,
                )?)
            }
            Self::Doctor => {
                decode::<EmptyInput>(args)?;
                Request::Doctor
            }
            Self::Approve if is_batch => {
                let batch: BatchInput = decode(args)?;
                ensure!(!batch.reviews.is_empty(), "Provide at least one review.");
                Request::Approve(ApprovalRequest::Batch(
                    batch
                        .reviews
                        .into_iter()
                        .map(|item| ReviewRequest::from_item(item).map(ApprovalItem::Review))
                        .collect::<Result<_>>()?,
                ))
            }
            Self::Approve => Request::Approve(ApprovalRequest::Review(decode(args)?)),
            Self::Revoke => Request::Revoke {
                path: decode::<PathInput>(args)?.path,
            },
        })
    }
}

fn decode<T: DeserializeOwned>(args: Value) -> Result<T> {
    Ok(serde_json::from_value(args)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyInput {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathInput {
    #[serde(deserialize_with = "nonblank")]
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchInput {
    reviews: Vec<Value>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct DiffInput {
    #[serde(deserialize_with = "optional_non_null")]
    base: Option<String>,
    #[serde(deserialize_with = "optional_non_null")]
    target: Option<String>,
    exact: bool,
    staged: bool,
    worktree: bool,
    growth: bool,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct CheckInput {
    scope: String,
    paths: Vec<String>,
    read_only: bool,
    no_cache: bool,
    limit: usize,
    offset: usize,
    summary_only: bool,
}

impl Default for CheckInput {
    fn default() -> Self {
        let defaults = CheckRequest::default();
        Self {
            scope: "project".into(),
            paths: Vec::new(),
            read_only: defaults.read_only,
            no_cache: defaults.no_cache,
            limit: defaults.limit,
            offset: defaults.offset,
            summary_only: defaults.summary_only,
        }
    }
}

impl TryFrom<CheckInput> for CheckRequest {
    type Error = anyhow::Error;

    fn try_from(input: CheckInput) -> Result<Self> {
        ensure!(
            input.scope == "paths" || input.paths.is_empty(),
            "Use the paths scope to select specific files."
        );
        let scope = match input.scope.as_str() {
            "project" => Scope::Project,
            "paths" => path_scope(input.paths)?,
            "changed" => Scope::Changed,
            "staged" => Scope::Staged,
            _ => bail!("Expected scope to be project, paths, changed or staged."),
        };
        Ok(Self {
            scope,
            read_only: input.read_only,
            no_cache: input.no_cache,
            limit: input.limit,
            offset: input.offset,
            summary_only: input.summary_only,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {
    #[serde(default, deserialize_with = "optional_non_null")]
    origin: Option<String>,
    #[serde(default, deserialize_with = "optional_non_null")]
    min_lines: Option<u64>,
    #[serde(default, deserialize_with = "optional_non_null")]
    max_lines: Option<u64>,
}

fn optional_non_null<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(input).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::request::DiffTarget;
    use serde_json::json;

    #[test]
    fn diff_validates_mcp_flags_and_defaults_the_worktree_base() {
        let request = |args: Value| ToolName::Diff.request(args.as_object().unwrap().clone());
        let Request::Diff(diff) = request(json!({"worktree": true})).unwrap() else {
            panic!("expected a diff request");
        };
        assert_eq!(diff.base, "HEAD");
        assert!(matches!(diff.target, DiffTarget::Worktree));

        for args in [
            json!({"worktree": true, "staged": true}),
            json!({"worktree": true, "exact": true}),
            json!({"staged": true, "target": "HEAD"}),
            json!({"worktree": true, "base": null}),
            json!({"base": "HEAD", "staged": null}),
            json!({"base": "HEAD", "exact": true, "target": " "}),
        ] {
            assert!(request(args.clone()).is_err(), "{args}");
        }
    }
}
