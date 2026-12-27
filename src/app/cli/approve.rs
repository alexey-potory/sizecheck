use super::required;
use crate::app::request::{ApprovalItem, ApprovalRequest, ReviewRequest};
use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::Value;
use std::path::PathBuf;

#[derive(Args)]
pub(super) struct ApproveArgs {
    /// File to measure and approve. Use --review-id to approve a specific review.
    #[arg(required_unless_present_any = ["review_id", "batch"], conflicts_with_all = ["review_id", "batch"])]
    path: Option<String>,
    #[arg(long, conflicts_with = "batch")]
    review_id: Option<String>,
    #[arg(long, required_unless_present = "batch", conflicts_with = "batch")]
    reason: Option<String>,
    /// Read a JSON array of reviews with a review_id and reason for each file.
    #[arg(long)]
    batch: Option<PathBuf>,
}

impl ApproveArgs {
    pub(super) fn request(self) -> Result<ApprovalRequest> {
        if let Some(path) = self.batch {
            let contents = std::fs::read(&path)
                .with_context(|| format!("Cannot read batch file '{}'", path.display()))?;
            let reviews: Vec<Value> = serde_json::from_slice(&contents)
                .with_context(|| format!("Cannot parse batch file '{}'", path.display()))?;
            ensure!(!reviews.is_empty(), "Provide at least one review.");
            let items = reviews
                .into_iter()
                .map(|value| {
                    let review_id = value
                        .get("review_id")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    match ReviewRequest::from_item(value) {
                        Ok(review) => ApprovalItem::Review(review),
                        Err(error) => ApprovalItem::Invalid {
                            review_id,
                            message: format!("Invalid approval batch item. {error}"),
                        },
                    }
                })
                .collect();
            return Ok(ApprovalRequest::Batch(items));
        }

        let reason = required(
            self.reason.context("Provide an approval reason.")?,
            "reason",
        )?;
        if let Some(path) = self.path {
            return Ok(ApprovalRequest::Path {
                path: required(path, "path")?,
                reason,
            });
        }
        let review_id = required(
            self.review_id.context("Provide a file or a review ID.")?,
            "review_id",
        )?;
        Ok(ApprovalRequest::Review(ReviewRequest { review_id, reason }))
    }
}
