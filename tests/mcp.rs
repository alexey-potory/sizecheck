use serde_json::json;

mod mcp_support;
use mcp_support::McpClient;

#[test]
fn check_reports_structured_review_findings_over_stdio() {
    let project = tempfile::tempdir().unwrap();
    let source = (0..301)
        .map(|i| format!("const N{i}: usize = {i};\n"))
        .collect::<String>();
    std::fs::write(project.path().join("example.rs"), source).unwrap();
    let mut client = McpClient::start(project.path());
    let reply = client.request("tools/list", json!({}));
    let tools = reply["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|tool| tool["name"] == "approve"));
    assert!(
        tools
            .iter()
            .any(|tool| tool["name"] == "check" && tool["outputSchema"].is_object())
    );

    let result = client.call("check", json!({}));
    assert_eq!(result["isError"], false, "{result}");
    let check = &result["structuredContent"];
    assert_eq!(check["status"], "review_required");
    assert_eq!(check["findings"][0]["path"], "example.rs");
    assert_eq!(check["findings"][0]["lines"], 301);
    assert!(!project.path().join(".sizecheck").exists());
}

#[test]
fn human_mode_hides_and_blocks_mcp_approval_tools() {
    let project = tempfile::tempdir().unwrap();
    let data = project.path().join(".sizecheck");
    std::fs::create_dir(&data).unwrap();
    std::fs::write(
        data.join("config.toml"),
        "version = 1\n[approval]\nmode = \"human\"\n",
    )
    .unwrap();
    let mut client = McpClient::start(project.path());
    let reply = client.request("tools/list", json!({}));
    let tools = reply["result"]["tools"].as_array().unwrap();
    assert!(
        !tools
            .iter()
            .any(|tool| tool["name"] == "approve" || tool["name"] == "revoke")
    );

    let reply = client.request(
        "tools/call",
        json!({
            "name": "approve", "arguments": { "review_id": "unused", "reason": "A reason." }
        }),
    );
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    assert_eq!(
        reply["result"]["structuredContent"]["code"],
        "human_approval_required"
    );
}

#[test]
fn malformed_check_arguments_do_not_start_a_check() {
    let project = tempfile::tempdir().unwrap();
    let data = project.path().join(".sizecheck");
    std::fs::create_dir(&data).unwrap();
    std::fs::write(data.join("config.toml"), "version = 1\n").unwrap();
    let mut client = McpClient::start(project.path());
    for arguments in [
        json!({ "read_only": "true" }),
        json!({ "read_only": null }),
        json!({ "scope": ["staged"] }),
        json!({ "scope": {"project": null} }),
        json!({ "scope": "paths", "paths": "example.rs" }),
        json!({ "readOnly": true }),
    ] {
        let reply = client.request(
            "tools/call",
            json!({
                "name": "check", "arguments": arguments
            }),
        );
        assert_eq!(reply["result"]["isError"], true, "{reply}");
        assert!(!data.join("local").exists());
    }
}

#[test]
fn approval_rejects_a_same_size_edit_after_review() {
    let project = tempfile::tempdir().unwrap();
    let data = project.path().join(".sizecheck");
    std::fs::create_dir(&data).unwrap();
    std::fs::write(
        data.join("config.toml"),
        "version = 1\n[defaults]\nmax_lines = 1\n",
    )
    .unwrap();
    let source = project.path().join("example.rs");
    std::fs::write(&source, "const FIRST: i32 = 1;\nconst NEXT: i32 = 2;\n").unwrap();
    let mut client = McpClient::start(project.path());
    let explain = json!({ "name": "explain", "arguments": { "path": "example.rs" } });
    let first = client.request("tools/call", explain.clone());
    let review_id = first["result"]["structuredContent"]["review_id"]
        .as_str()
        .unwrap();

    std::fs::write(&source, "const FIRST: i32 = 0;\nconst NEXT: i32 = 2;\n").unwrap();
    let stale = client.request("tools/call", json!({
        "name": "approve", "arguments": { "review_id": review_id, "reason": "Two related constants." }
    }));
    assert_eq!(stale["result"]["isError"], true, "{stale}");
    assert_eq!(
        stale["result"]["structuredContent"]["status"],
        "stale_review"
    );
    assert!(!data.join("approvals.toml").exists());

    let fresh = client.request("tools/call", explain);
    let review_id = fresh["result"]["structuredContent"]["review_id"]
        .as_str()
        .unwrap();
    let approved = client.request("tools/call", json!({
        "name": "approve", "arguments": { "review_id": review_id, "reason": "Two related constants." }
    }));
    assert_eq!(approved["result"]["isError"], false, "{approved}");
    assert_eq!(approved["result"]["structuredContent"]["ceiling"], 2);
}
