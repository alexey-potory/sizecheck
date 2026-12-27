use super::*;

#[test]
fn diff_exits_incomplete_for_unknown_refs_unrelated_history_and_invalid_policy() {
    let dir = repository();
    let root = dir.path();
    code(root, "example.rs", 290);
    let base = commit(root, "Initial");
    let unrelated = git(
        root,
        &["commit-tree", "HEAD^{tree}", "-m", "Unrelated root"],
    );
    fs::create_dir(root.join(".sizecheck")).unwrap();
    fs::write(root.join(".sizecheck/config.toml"), "invalid policy").unwrap();
    commit(root, "Invalid policy");

    for (reference, context) in [
        ("unknown-reference", "unknown-reference"),
        (&unrelated, "merge base"),
        (&base, "config.toml"),
    ] {
        let output = sizecheck(root, &["diff", "--base", reference, "--json"], 2);
        if !output.stdout.is_empty() {
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(report["status"], "incomplete");
        }
        let diagnostic = format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(diagnostic.to_lowercase().contains(context), "{diagnostic}");
    }
}

#[test]
fn incomplete_measurements_keep_other_results_and_take_precedence_in_strict_mode() {
    let dir = repository();
    let root = dir.path();
    code(root, "first.rs", 120);
    let base = commit(root, "Start with one file");
    code(root, "first.rs", 390);
    fs::write(root.join("broken.rs"), [0xff, 0x80]).unwrap();
    commit(root, "Include unreadable source");

    let report = diff(root, &base, &["--strict"], 2);
    assert_eq!(report["status"], "incomplete");
    assert_eq!(report["summary"]["new"], 1);
    assert_eq!(report["errors"][0]["path"], "broken.rs");
    assert_eq!(report["findings"][0]["path"], "first.rs");
    let mut mcp = McpClient::start(root);
    let response = mcp.call("diff", json!({"base":base}));
    assert_eq!(response["isError"], true);
    assert_eq!(response["structuredContent"], report);
}

#[test]
fn malformed_committed_approvals_fail_even_with_valid_working_tree_records() {
    let dir = repository();
    let root = dir.path();
    code(root, "example.rs", 320);
    let base = commit(root, "Original file");
    fs::create_dir(root.join(".sizecheck")).unwrap();
    let approvals = root.join(".sizecheck/approvals.toml");
    fs::write(&approvals, "version = 999").unwrap();
    commit(root, "Invalid approvals");
    fs::write(approvals, "version = 1").unwrap();
    let report = diff(root, &base, &[], 2);
    assert_eq!(report["status"], "incomplete");
    assert!(
        report["message"]
            .as_str()
            .unwrap()
            .contains("approvals.toml")
    );
}
