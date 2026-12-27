use super::*;

#[test]
fn diff_uses_the_merge_base_and_committed_content_for_cli_and_mcp() {
    let dir = repository();
    let root = dir.path();
    code(root, "parser.rs", 290);
    let common = commit(root, "Common ancestor");
    code(root, "parser.rs", 650);
    code(root, "base-only.rs", 700);
    let base = commit(root, "Change on base side");
    git(root, &["switch", "--detach", &common]);
    fs::write(
        root.join("parser.rs"),
        "const N: u32 = 1;\n\n// skipped\n".repeat(340),
    )
    .unwrap();
    let target = commit(root, "Change on target side");

    let cli = diff(
        root,
        &base,
        &["--target", &target, "--growth", "--strict"],
        1,
    );
    assert_eq!(cli["status"], "review_required");
    assert_eq!(cli["read_only"], true);
    assert_eq!(cli["mode"], "merge_base");
    assert_eq!(cli["base"], base);
    assert_eq!(cli["merge_base"], common);
    assert_eq!(cli["target"], target);
    assert_eq!(cli["findings"].as_array().unwrap().len(), 1);
    let finding = item(&cli, "findings", "parser.rs");
    assert_eq!(finding["change"], "new");
    assert_eq!(finding["before"]["lines"], 290);
    assert_eq!(finding["after"]["lines"], 340);
    assert_eq!(finding["after"]["excess"], 40);
    assert!(finding.get("review_id").is_none());
    assert!(finding["after"].get("review_id").is_none());
    assert_eq!(item(&cli, "growth", "parser.rs")["delta"], 50);
    assert!(!root.join(".sizecheck").exists());

    let exact = diff(
        root,
        &base,
        &["--target", &target, "--exact", "--strict"],
        0,
    );
    assert_eq!(exact["status"], "ok");
    assert_eq!(exact["mode"], "exact");
    assert_eq!(exact["base"], base);
    assert_eq!(exact["target"], target);
    assert!(exact.get("merge_base").is_none());
    let parser = item(&exact, "findings", "parser.rs");
    assert_eq!(parser["before"]["lines"], 650);
    assert_eq!(parser["after"]["lines"], 340);
    assert_eq!(parser["change"], "improved");
    assert_eq!(
        item(&exact, "findings", "base-only.rs")["change"],
        "resolved"
    );

    code(root, "parser.rs", 999);
    git(root, &["add", "parser.rs"]);
    code(root, "local-only.rs", 777);
    fs::create_dir_all(root.join(".sizecheck/local")).unwrap();
    fs::write(root.join(".sizecheck/config.toml"), "(invalid TOML)").unwrap();
    fs::write(root.join(".sizecheck/local/cache.sqlite"), "broken cache").unwrap();
    let status_before = git(root, &["status", "--short"]);
    assert_eq!(diff(root, &base, &["--growth"], 0), cli);
    let mut mcp = McpClient::start(root);
    let tools = mcp.request("tools/list", json!({}));
    assert!(
        tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "diff" && tool["annotations"]["readOnlyHint"] == true)
    );
    let result = mcp.call("diff", json!({"base":base, "growth":true}));
    assert_eq!(result["isError"], false, "{result}");
    assert_eq!(result["structuredContent"], cli);
    let result = mcp.call("diff", json!({"base":base, "target":target, "exact":true}));
    assert_eq!(result["isError"], false, "{result}");
    assert_eq!(result["structuredContent"], exact);
    assert_eq!(git(root, &["status", "--short"]), status_before);
    assert_eq!(
        fs::read(root.join(".sizecheck/local/cache.sqlite")).unwrap(),
        b"broken cache"
    );
}

#[test]
fn exact_diff_compares_unrelated_commits_directly() {
    let dir = repository();
    let root = dir.path();
    code(root, "first.rs", 290);
    git(root, &["add", "--all"]);
    let tree = git(root, &["write-tree"]);
    let base = git(root, &["commit-tree", &tree, "-m", "Unrelated root"]);
    code(root, "first.rs", 340);
    let target = commit(root, "Different root");

    let report = diff(root, &base, &["--exact", "--growth", "--strict"], 1);
    assert_eq!(report["base"], base);
    assert_eq!(report["target"], target);
    assert_eq!(item(&report, "findings", "first.rs")["change"], "new");
    assert_eq!(item(&report, "growth", "first.rs")["delta"], 50);
}

fn local_diff(root: &Path, args: &[&str], exit: i32) -> Value {
    let mut command = vec!["diff", "--json"];
    command.extend(args);
    serde_json::from_slice(&sizecheck(root, &command, exit).stdout).unwrap()
}

#[test]
fn staged_and_worktree_diff_use_their_own_content_and_policy() {
    let dir = repository();
    let root = dir.path();
    let config = root.join(".sizecheck/config.toml");
    let approvals = root.join(".sizecheck/approvals.toml");
    let ignore = root.join(".gitignore");
    sizecheck(root, &["init"], 0);
    code(root, "growing.rs", 250);
    let older = commit(root, "Original file");
    code(root, "growing.rs", 280);
    code(root, "approved.rs", 420);
    code(root, "excluded.rs", 410);
    code(root, "deleted.rs", 440);
    let base = commit(root, "Committed files");

    code(root, "growing.rs", 340);
    fs::write(&config, "version = 1\n[files]\n'growing.rs' = 350\n").unwrap();
    fs::write(&ignore, "excluded.rs\n").unwrap();
    sizecheck(
        root,
        &["approve", "approved.rs", "--reason", "Reviewed."],
        0,
    );
    fs::remove_file(root.join("deleted.rs")).unwrap();
    git(
        root,
        &[
            "add",
            "--",
            ".gitignore",
            ".sizecheck/config.toml",
            ".sizecheck/approvals.toml",
            "growing.rs",
            "deleted.rs",
        ],
    );

    code(root, "growing.rs", 390);
    code(root, "deleted.rs", 440);
    code(root, "local-only.rs", 360);
    code(root, "scratch.rs", 500);
    fs::write(&config, "version = 1\n[files]\n'growing.rs' = 370\n").unwrap();
    fs::write(&approvals, "version = 1\n").unwrap();
    fs::write(&ignore, "scratch.rs\n").unwrap();
    fs::create_dir_all(root.join(".sizecheck/local")).unwrap();
    let cache = root.join(".sizecheck/local/cache.sqlite");
    fs::write(&cache, "broken cache").unwrap();
    let status_before = git(root, &["status", "--short"]);
    let index = root.join(".git/index");
    let index_before = fs::read(&index).unwrap();

    let staged = local_diff(root, &["--staged", "--growth", "--strict"], 0);
    assert_eq!(staged["status"], "ok");
    assert_eq!(staged["mode"], "staged");
    assert_eq!(staged["base"], base);
    assert_eq!(staged["target"], "staged");
    assert_eq!(staged["read_only"], true);
    assert!(staged.get("merge_base").is_none());
    let growth = item(&staged, "growth", "growing.rs");
    assert_eq!(growth["before"], 280);
    assert_eq!(growth["after"], 340);
    let policy = item(&staged, "policy_changes", "growing.rs");
    assert_eq!(policy["under_base_policy"]["excess"], 40);
    assert_eq!(policy["after"]["threshold"], 350);
    assert_eq!(policy["after"]["excess"], 0);
    assert_eq!(
        item(&staged, "policy_changes", "approved.rs")["effects"],
        json!(["approval_added"])
    );
    assert_eq!(
        item(&staged, "policy_changes", "excluded.rs")["effects"],
        json!(["ignored"])
    );
    assert_eq!(item(&staged, "findings", "deleted.rs")["deleted"], true);
    assert_eq!(staged["growth"].as_array().unwrap().len(), 1);

    let worktree = local_diff(root, &["--worktree", "--growth", "--strict"], 1);
    assert_eq!(worktree["status"], "review_required");
    assert_eq!(worktree["mode"], "worktree");
    assert_eq!(worktree["base"], base);
    assert_eq!(worktree["target"], "worktree");
    assert_eq!(worktree["read_only"], true);
    assert!(worktree.get("merge_base").is_none());
    let growing = item(&worktree, "findings", "growing.rs");
    assert_eq!(growing["after"]["lines"], 390);
    assert_eq!(growing["after"]["threshold"], 370);
    assert_eq!(growing["after"]["excess"], 20);
    assert_eq!(item(&worktree, "findings", "local-only.rs")["added"], true);
    assert_eq!(worktree["findings"].as_array().unwrap().len(), 2);
    assert_eq!(worktree["growth"].as_array().unwrap().len(), 2);
    assert_eq!(worktree["policy_changes"].as_array().unwrap().len(), 1);

    let older_base = diff(root, &older, &["--staged", "--growth"], 0);
    assert_eq!(older_base["base"], older);
    assert_eq!(item(&older_base, "growth", "growing.rs")["before"], 250);
    let mut mcp = McpClient::start(root);
    for (args, expected) in [
        (json!({"staged":true, "growth":true}), staged),
        (json!({"worktree":true, "growth":true}), worktree),
    ] {
        let response = mcp.call("diff", args);
        assert_eq!(response["isError"], false, "{response}");
        assert_eq!(response["structuredContent"], expected);
    }

    assert_eq!(fs::read(index).unwrap(), index_before);
    assert_eq!(git(root, &["status", "--short"]), status_before);
    assert_eq!(fs::read(&cache).unwrap(), b"broken cache");
    assert_eq!(fs::read_to_string(approvals).unwrap(), "version = 1\n");
    assert_eq!(
        fs::read_to_string(config).unwrap(),
        "version = 1\n[files]\n'growing.rs' = 370\n"
    );
}

#[test]
fn conflicting_diff_modes_are_rejected_by_cli_and_mcp() {
    let dir = repository();
    let root = dir.path();
    let output = sizecheck(root, &["diff", "--staged", "--worktree"], 2);
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
        diagnostic.contains("staged") && diagnostic.contains("worktree"),
        "{diagnostic}"
    );
    let mut mcp = McpClient::start(root);
    let response = mcp.call("diff", json!({"staged":true, "worktree":true}));
    assert_eq!(response["isError"], true, "{response}");
    assert_eq!(response["structuredContent"]["code"], "invalid_arguments");
}
