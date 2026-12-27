use std::sync::Arc;

use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use serde_json::{Value, json};

use super::input::ToolName;
use crate::app::request::CheckRequest;

pub(super) fn tools(human_mode: bool) -> Vec<Tool> {
    ToolName::ALL
        .into_iter()
        .filter(|name| !human_mode || !name.writes_approval())
        .map(tool)
        .collect()
}

pub(super) fn tool(name: ToolName) -> Tool {
    let path = json!({
        "type": "string", "minLength": 1, "description": "Path relative to the project root."
    });
    let path_schema = || {
        json!({
            "type": "object", "required": ["path"], "properties": { "path": path }
        })
    };
    let enabled =
        |field: &str| json!({ "required": [field], "properties": { (field): { "const": true } } });
    let (description, input, read_only) = match name {
        ToolName::Diff => (
            "Compare file sizes and policy between Git revisions or with local changes. New and worsened findings require review.",
            json!({
                "type": "object",
                "properties": {
                    "base": { "type": "string", "pattern": "\\S", "description": "Reference branch or commit. Defaults to HEAD for staged and worktree comparisons." },
                    "target": { "type": "string", "pattern": "\\S", "description": "Commit to review in a comparison between commits. Defaults to HEAD." },
                    "exact": { "type": "boolean", "default": false, "description": "Start the comparison at the specified base commit." },
                    "staged": { "type": "boolean", "default": false, "description": "Compare the base with the Git index." },
                    "worktree": { "type": "boolean", "default": false, "description": "Compare the base with the working tree." },
                    "growth": { "type": "boolean", "default": false, "description": "List files that gained code lines, including additions." }
                },
                "if": { "anyOf": [enabled("staged"), enabled("worktree")] },
                "then": { "not": { "anyOf": [
                    { "required": ["target"] },
                    enabled("exact"),
                    { "allOf": [enabled("staged"), enabled("worktree")] }
                ] } },
                "else": { "required": ["base"] }
            }),
            true,
        ),
        ToolName::Check => (
            "Check file sizes. A normal check may lower or remove existing exceptions. Use read_only to preview.",
            json!({
                "type": "object",
                "properties": {
                    "scope": {
                        "type": "string", "enum": ["project", "paths", "changed", "staged"], "default": "project",
                        "description": "The staged scope reads the Git index without writing project data."
                    },
                    "paths": { "type": "array", "items": path, "description": "Files and directories for the paths scope." },
                    "no_cache": { "type": "boolean", "default": false },
                    "read_only": { "type": "boolean", "default": false },
                    "limit": { "type": "integer", "minimum": 0, "default": CheckRequest::default().limit },
                    "offset": { "type": "integer", "minimum": 0, "default": 0 },
                    "summary_only": { "type": "boolean", "default": false }
                },
                "if": { "required": ["scope"], "properties": { "scope": { "const": "paths" } } },
                "then": { "required": ["paths"], "properties": { "paths": { "minItems": 1 } } },
                "else": { "properties": { "paths": { "maxItems": 0 } } }
            }),
            false,
        ),
        ToolName::Explain => (
            "Show the measurements and size rule applied to a file.",
            path_schema(),
            true,
        ),
        ToolName::Budget => (
            "Show how many code lines a file can gain before it needs review. Uses its current rule and any applicable size exception.",
            path_schema(),
            true,
        ),
        ToolName::ListApprovals => (
            "List stored exceptions, including baseline entries. Size filters use the current measured size.",
            json!({
                "type": "object",
                "properties": {
                    "origin": { "type": "string", "enum": ["agent", "human", "baseline"] },
                    "min_lines": { "type": "integer", "minimum": 0 },
                    "max_lines": { "type": "integer", "minimum": 0 }
                }
            }),
            true,
        ),
        ToolName::Doctor => (
            "Report configuration, exception and cache issues without changing project data.",
            json!({ "type": "object", "properties": {} }),
            true,
        ),
        ToolName::Approve => {
            let review_id = json!({ "type": "string", "minLength": 1, "description": "Review ID returned by check or explain." });
            let reason = json!({ "type": "string", "minLength": 1, "description": "Explain why this file should keep its reviewed size." });
            (
                "Record a reviewed size exception. Supply review_id and reason for one review, or reviews for a batch.",
                json!({
                    "type": "object",
                    "properties": {
                        "review_id": review_id, "reason": reason,
                        "reviews": {
                            "type": "array", "minItems": 1,
                            "items": {
                                "type": "object",
                                "required": ["review_id", "reason"],
                                "properties": { "review_id": review_id, "reason": reason },
                                "additionalProperties": false
                            }
                        }
                    },
                    "oneOf": [
                        { "required": ["review_id", "reason"], "not": { "required": ["reviews"] } },
                        { "required": ["reviews"], "not": { "anyOf": [
                            { "required": ["review_id"] }, { "required": ["reason"] }
                        ] } }
                    ]
                }),
                false,
            )
        }
        ToolName::Revoke => ("Withdraw a stored size exception.", path_schema(), false),
    };
    let mut input = object(input);
    input.insert("additionalProperties".into(), Value::Bool(false));
    let mut output = json!({
        "type": "object",
        "required": ["status"],
        "properties": {
            "status": { "type": "string" },
            "message": { "type": "string" }
        }
    });
    if matches!(name, ToolName::Diff) {
        let fields = &mut output["properties"];
        fields["read_only"] = json!({ "const": true });
        for field in ["base", "merge_base", "target"] {
            fields[field] = json!({ "type": "string" });
        }
        fields["mode"] = json!({ "enum": ["merge_base", "exact", "staged", "worktree"] });
        fields["summary"] = json!({ "type": "object" });
        fields["approval_mode"] = json!({ "type": "object" });
        for field in [
            "findings",
            "policy_changes",
            "policy_files",
            "growth",
            "errors",
        ] {
            fields[field] = json!({ "type": "array" });
        }
    }
    if matches!(name, ToolName::Budget) {
        let fields = &mut output["properties"];
        fields["path"] = json!({ "type": "string" });
        fields["read_only"] = json!({ "const": true });
        fields["ceiling"] = json!({ "type": ["integer", "null"], "minimum": 0 });
        fields["exclusion"] = json!({ "type": "object" });
        for field in ["lines", "threshold", "limit", "remaining", "excess"] {
            fields[field] = json!({ "type": "integer", "minimum": 0 });
        }
    }
    if matches!(name, ToolName::Check) {
        output["properties"]["read_only"] = json!({ "type": "boolean" });
        output["properties"]["changes_saved"] = json!({ "type": "boolean" });
        output["properties"]["summary"] = json!({
            "type": "object",
            "required": ["checked", "cached", "approved", "review_required", "errors", "warnings", "changes"],
            "properties": {
                "checked": { "type": "integer" },
                "cached": { "type": "integer" },
                "approved": { "type": "integer" },
                "review_required": { "type": "integer" },
                "errors": { "type": "integer" },
                "warnings": { "type": "integer" },
                "changes": { "type": "integer" }
            }
        });
        output["properties"]["findings"] = json!({
            "type": "array",
            "items": {
                "type": "object",
                "required": ["path", "lines", "threshold", "limit", "reason", "review_id"],
                "properties": {
                    "path": { "type": "string" },
                    "lines": { "type": "integer" },
                    "previous_lines": { "type": ["integer", "null"] },
                    "threshold": { "type": "integer" },
                    "ceiling": { "type": ["integer", "null"] },
                    "limit": { "type": "integer" },
                    "excess": { "type": "integer" },
                    "reason": { "type": "string" },
                    "review_id": { "type": "string" }
                }
            }
        });
        for field in ["errors", "warnings", "changes"] {
            output["properties"][field] = json!({ "type": "array" });
        }
    }
    Tool::new(name.as_str(), description, input)
        .with_raw_output_schema(Arc::new(object(output)))
        .with_annotations(
            ToolAnnotations::new()
                .read_only(read_only)
                .open_world(false),
        )
}

fn object(value: Value) -> JsonObject {
    match value {
        Value::Object(object) => object,
        _ => unreachable!("tool schemas are JSON objects"),
    }
}
