use anyhow::{Result, bail, ensure};
use rmcp::model::JsonObject;
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    app::request::{
        ApprovalItem, ApprovalRequest, CheckRequest, ListRequest, Request, ReviewRequest, nonblank,
        path_scope,
    },
    features::files::Scope,
};

#[derive(Clone, Copy)]
pub(super) enum ToolName {
    Check,
    Diff,
    Explain,
    ListApprovals,
    Doctor,
    Approve,
    Revoke,
}

impl ToolName {
    pub const ALL: [Self; 7] = [
        Self::Check,
        Self::Diff,
        Self::Explain,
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
            Self::Diff => Request::Diff(decode(args)?),
            Self::Explain => Request::Explain {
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
