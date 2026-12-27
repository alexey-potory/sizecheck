use serde_json::json;
use std::{fs, path::Path, process::Command};

mod mcp_support;

use mcp_support::McpClient;

fn project() -> tempfile::TempDir {
    let project = tempfile::tempdir().unwrap();
    let data = project.path().join(".sizecheck");
    fs::create_dir(&data).unwrap();
    fs::write(data.join("config.toml"), "[defaults]\nmax_lines = 1\n").unwrap();
    project
}

fn write_source(project: &Path, path: &str) {
    fs::write(project.join(path), "fn first() {}\nfn second() {}\n").unwrap();
}

#[test]
fn malformed_approval_envelopes_cannot_write() {
    let project = project();
    write_source(project.path(), "sample.rs");
    let mut mcp = McpClient::start(project.path());
    let explanation = mcp.call("explain", json!({"path": "sample.rs"}));
    let id = &explanation["structuredContent"]["review_id"];
    assert!(id.is_string(), "{explanation}");

    for args in [
        json!({"reviews":[[id,"Unexpected positional input"]]}),
        json!({"review_id":id,"reason":"One review","reviews":[{"review_id":id,"reason":"Batch item"}]}),
        json!({"review_id":id,"reason":"One review","reviews":null}),
        json!({"review_id":id,"reason":"Reviewed","extra":false}),
        json!({"reviews":[{"review_id":id,"reason":"Reviewed"},{"review_id":4,"reason":"Invalid ID type"}]}),
        json!({"reviews":[{"review_id":id,"reason":"Reviewed","extra":false}]}),
    ] {
        let response = mcp.call("approve", args.clone());
        assert_eq!(response["isError"], true, "{args}: {response}");
        assert_eq!(response["structuredContent"]["code"], "invalid_arguments");
        assert!(!project.path().join(".sizecheck/approvals.toml").exists());
        assert!(!project.path().join(".sizecheck/local").exists());
    }
}

#[test]
fn invalid_revocation_arguments_leave_approval_unchanged() {
    let project = project();
    write_source(project.path(), "sample.rs");
    let mut mcp = McpClient::start(project.path());
    let explanation = mcp.call("explain", json!({"path": "sample.rs"}));
    let id = &explanation["structuredContent"]["review_id"];
    let ok = mcp.call("approve", json!({"review_id":id,"reason":"Reviewed"}));
    assert_eq!(ok["isError"], false, "{ok}");
    let approvals = project.path().join(".sizecheck/approvals.toml");
    let before = fs::read(&approvals).unwrap();

    let response = mcp.call("revoke", json!({"path":"sample.rs","readOnly":true}));
    assert_eq!(response["isError"], true, "{response}");
    assert_eq!(response["structuredContent"]["code"], "invalid_arguments");
    assert_eq!(fs::read(approvals).unwrap(), before);
}

#[test]
fn other_tools_reject_arguments_outside_their_schema() {
    let project = project();
    write_source(project.path(), "sample.rs");
    let mut mcp = McpClient::start(project.path());
    for (name, args) in [
        ("diff", json!({})),
        ("diff", json!({"base":"   "})),
        ("diff", json!({"base":"HEAD", "target":null})),
        ("diff", json!({"base":"HEAD", "growth":"true"})),
        ("diff", json!({"base":"HEAD", "read_only":false})),
        ("explain", json!({"path":"sample.rs","extra":false})),
        ("explain", json!({"path":null})),
        ("doctor", json!({"extra":false})),
        ("list_approvals", json!({"min_lines":"999"})),
        ("list_approvals", json!({"max_lines":null})),
        ("list_approvals", json!({"origin":null})),
        ("list_approvals", json!({"origin":"other"})),
    ] {
        let response = mcp.call(name, args.clone());
        assert_eq!(response["isError"], true, "{name} {args}: {response}");
        assert_eq!(response["structuredContent"]["code"], "invalid_arguments");
    }
    assert!(!project.path().join(".sizecheck/local").exists());
}

#[test]
fn current_approval_policy_applies_after_tool_discovery() {
    let project = project();
    write_source(project.path(), "sample.rs");
    let mut mcp = McpClient::start(project.path());
    let discovery = mcp.request("tools/list", json!({}));
    let tools = discovery["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|tool| tool["name"] == "approve"));
    let explanation = mcp.call("explain", json!({"path":"sample.rs"}));
    let id = &explanation["structuredContent"]["review_id"];
    assert!(id.is_string(), "{explanation}");

    fs::write(
        project.path().join(".sizecheck/config.toml"),
        "[defaults]\nmax_lines = 1\n[approval]\nmode = 'human'\n",
    )
    .unwrap();
    for (name, args) in [
        ("approve", json!({"review_id":id,"reason":"Reviewed"})),
        ("revoke", json!({"path":"sample.rs"})),
    ] {
        let response = mcp.call(name, args);
        assert_eq!(response["isError"], true, "{response}");
        assert_eq!(
            response["structuredContent"]["code"],
            "human_approval_required"
        );
    }
    assert!(!project.path().join(".sizecheck/local").exists());
    assert!(!project.path().join(".sizecheck/approvals.toml").exists());
}

#[test]
fn a_stale_review_does_not_discard_valid_mcp_batch_items() {
    let project = project();
    write_source(project.path(), "first.rs");
    write_source(project.path(), "second.rs");
    let mut mcp = McpClient::start(project.path());
    let first = mcp.call("explain", json!({"path":"first.rs"}));
    let second = mcp.call("explain", json!({"path":"second.rs"}));
    fs::write(
        project.path().join("first.rs"),
        "fn edit() {}\nfn second() {}\n",
    )
    .unwrap();

    let result = mcp.call(
        "approve",
        json!({"reviews":[
            {"review_id":first["structuredContent"]["review_id"],"reason":"Reviewed first file"},
            {"review_id":second["structuredContent"]["review_id"],"reason":"Reviewed second file"}
        ]}),
    );
    assert_eq!(result["isError"], true, "{result}");
    assert_eq!(
        result["structuredContent"]["results"][0]["status"],
        "stale_review"
    );
    assert_eq!(result["structuredContent"]["results"][1]["status"], "ok");
    let list = mcp.call("list_approvals", json!({}));
    let approvals = list["structuredContent"]["approvals"].as_array().unwrap();
    assert_eq!(approvals.len(), 1);
    assert_eq!(approvals[0]["path"], "second.rs");
}

#[test]
fn staged_mcp_check_is_read_only_even_when_the_client_requests_writes() {
    let project = project();
    let root = project.path();
    let git = |args: &[&str]| {
        let outcome = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(
            outcome.status.success(),
            "{}",
            String::from_utf8_lossy(&outcome.stderr)
        );
    };
    git(&["init", "-q"]);
    write_source(root, "sample.rs");
    git(&["add", "--", "sample.rs"]);
    fs::write(root.join("sample.rs"), "fn first() {}\n").unwrap();

    let mut mcp = McpClient::start(root);
    let result = mcp.call("check", json!({"scope":"staged","read_only":false}));
    let response = &result["structuredContent"];
    assert_eq!(result["isError"], false, "{result}");
    assert_eq!(response["read_only"], true);
    assert_eq!(response["findings"][0]["lines"], 2);
    assert!(!root.join(".sizecheck/local").exists());
    assert!(!root.join(".sizecheck/approvals.toml").exists());
}
