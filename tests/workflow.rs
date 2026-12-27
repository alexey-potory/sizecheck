use serde_json::Value;
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn run(root: &Path, args: &[&str], code: i32) -> Value {
    let output = command(root, args).output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn command(root: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_sizecheck"));
    cmd.arg("--root").arg(root).arg("--json").args(args);
    cmd
}

#[test]
fn unknown_source_encoding_is_reported_but_binary_files_are_skipped() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("legacy.cs"),
        b"// \xcf\xf0\xe8\xe2\xe5\xf2\nclass Test {}",
    )
    .unwrap();
    fs::write(dir.path().join("data.cs"), b"\0\x80\xff").unwrap();
    let result = run(dir.path(), &["check"], 2);
    assert_eq!(result["summary"]["errors"], 1);
    assert_eq!(result["errors"][0]["path"], "legacy.cs");
    assert_eq!(result["status"], "incomplete");
}

#[cfg(windows)]
#[test]
fn explicit_file_spelling_uses_the_same_approval_as_project_scans() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    run(root, &["init"], 0);
    write(root, "Parser.rs", 350);
    if !root.join("parser.rs").exists() {
        return;
    }
    run(root, &["approve", "parser.rs", "--reason", "One parser"], 0);
    let result = run(root, &["check", "--strict"], 0);
    assert_eq!(result["summary"]["approved"], 1);
    assert_eq!(run(root, &["revoke", "PARSER.RS"], 0)["revoked"], true);
}

fn write(root: &Path, name: &str, n: usize) {
    fs::write(root.join(name), "let value = 42; // comment\n".repeat(n)).unwrap();
}

#[test]
fn uninitialized_check_is_read_only_and_respects_the_boundary() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    write(root, "big.rs", 301);
    write(root, "small.rs", 300);
    write(root, "ignored.md", 1000);
    let result = run(root, &["check", "--strict"], 1);
    assert_eq!(result["summary"]["checked"], 2);
    assert_eq!(result["summary"]["review_required"], 1);
    assert_eq!(result["findings"][0]["lines"], 301);
    assert_eq!(result["read_only"], true);
    assert!(!root.join(".sizecheck").exists());
}

#[test]
fn shrinking_lowers_the_ceiling_across_restarts_and_cache_loss() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    run(root, &["init"], 0);
    write(root, "a.rs", 200);
    run(root, &["check"], 0);
    write(root, "a.rs", 500);
    let first = run(root, &["check"], 0);
    assert_eq!(first["findings"][0]["reason"], "threshold_crossed");
    let repeated = run(root, &["check", "--strict"], 1);
    assert_eq!(repeated["summary"]["cached"], 1);
    let token = first["findings"][0]["review_id"].as_str().unwrap();
    run(
        root,
        &["approve", "--review-id", token, "--reason", "One workflow"],
        0,
    );
    run(root, &["check", "--strict"], 0);
    let approvals = root.join(".sizecheck/approvals.toml");
    let cache = root.join(".sizecheck/local/cache.sqlite");
    let before = fs::read(&approvals).unwrap();
    let cached = fs::read(&cache).unwrap();
    write(root, "a.rs", 450);
    let preview = run(root, &["check", "--read-only"], 0);
    assert_eq!(preview["changes"][0]["ceiling"], 450);
    assert_eq!(fs::read(&approvals).unwrap(), before);
    assert_eq!(fs::read(&cache).unwrap(), cached);
    run(root, &["check"], 0);
    fs::remove_file(cache).unwrap();
    write(root, "a.rs", 480);
    let growth = run(root, &["check", "--strict"], 1);
    assert_eq!(growth["findings"][0]["ceiling"], 450);
    assert!(growth["findings"][0]["previous_lines"].is_null());
    run(root, &["check", "--strict"], 1);
    write(root, "a.rs", 300);
    run(root, &["check", "--strict"], 0);
    assert_eq!(
        run(root, &["list-approvals"], 0)["approvals"],
        serde_json::json!([])
    );
    write(root, "a.rs", 301);
    run(root, &["check", "--strict"], 1);
}

#[test]
fn stale_same_size_edit_does_not_cancel_other_batch_items() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    run(root, &["init"], 0);
    write(root, "a.rs", 350);
    write(root, "b.rs", 340);
    let check = run(root, &["check"], 0);
    let reviews: Vec<_> = check["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| serde_json::json!({"review_id":item["review_id"],"reason":"Reviewed the file"}))
        .collect();
    let file = root.join("requests.json");
    fs::write(&file, serde_json::to_vec(&reviews).unwrap()).unwrap();
    fs::write(
        root.join("a.rs"),
        "let value = 43; // comment\n".repeat(350),
    )
    .unwrap();
    let result = run(root, &["approve", "--batch", file.to_str().unwrap()], 2);
    assert_eq!(result["results"][0]["status"], "stale_review");
    assert_eq!(result["results"][1]["status"], "ok");
    let list = run(root, &["list-approvals", "--origin", "human"], 0);
    assert_eq!(list["approvals"][0]["path"], "b.rs");
    assert_eq!(list["approvals"].as_array().unwrap().len(), 1);
}

#[test]
fn partial_scans_keep_other_exceptions_and_detect_policy_changes() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    run(root, &["init"], 0);
    write(root, "a.rs", 410);
    run(root, &["baseline"], 0);
    assert!(
        !command(root, &["baseline"])
            .output()
            .unwrap()
            .status
            .success()
    );
    write(root, "b.rs", 380);
    let failed = run(root, &["check", "b.rs", "missing.rs"], 2);
    assert_eq!(failed["status"], "incomplete");
    assert_eq!(failed["summary"]["review_required"], 1);
    let list = run(root, &["list-approvals", "--origin", "baseline"], 0);
    assert_eq!(list["approvals"][0]["path"], "a.rs");
    fs::write(
        root.join(".sizecheck/config.toml"),
        "[defaults]\nmax_lines=250\n",
    )
    .unwrap();
    let result = run(root, &["check", "a.rs", "--strict"], 1);
    assert_eq!(result["findings"][0]["reason"], "threshold_tightened");
}

#[test]
fn concurrent_approval_updates_do_not_lose_each_other() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    run(root, &["init"], 0);
    let mut children = Vec::new();
    for path in ["a.rs", "b.rs", "c.rs", "d.rs"] {
        write(root, path, 370);
        children.push(
            command(root, &["approve", path, "--reason", "Reviewed as one unit"])
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap(),
        );
    }
    for mut child in children {
        assert!(child.wait().unwrap().success())
    }
    assert_eq!(
        run(root, &["check", "--strict"], 0)["summary"]["approved"],
        4
    );
}

#[test]
fn tightening_a_rule_does_not_suspend_ceiling_reductions() {
    for size in [400, 280] {
        let dir = tempdir().unwrap();
        let root = dir.path();
        run(root, &["init"], 0);
        write(root, "a.rs", 500);
        run(root, &["approve", "a.rs", "--reason", "Reviewed"], 0);
        let config = root.join(".sizecheck/config.toml");
        fs::write(&config, "[defaults]\nmax_lines=250\n").unwrap();
        write(root, "a.rs", size);
        let preview = run(root, &["check", "--strict", "--read-only"], 1);
        let explain = run(root, &["explain", "a.rs"], 0);
        assert_eq!(preview["findings"][0]["review_id"], explain["review_id"]);
        assert_eq!(preview["findings"][0]["excess"], size - 250);
        let saved = run(root, &["check", "--strict"], 1);
        assert_eq!(saved["summary"]["changes"], 1);
        let current = run(root, &["explain", "a.rs"], 0);
        assert_eq!(saved["findings"][0]["review_id"], current["review_id"]);
        fs::write(&config, "[defaults]\nmax_lines=300\n").unwrap();
        write(root, "a.rs", 490);
        let next = run(root, &["check", "--strict"], 1);
        assert_eq!(next["findings"][0]["excess"], 490 - size.max(300));
    }
}

#[test]
fn replacing_a_reviewed_file_with_a_directory_invalidates_the_request() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    run(root, &["init"], 0);
    write(root, "a.rs", 330);
    let explanation = run(root, &["explain", "a.rs"], 0);
    let token = explanation["review_id"].as_str().unwrap();
    fs::remove_file(root.join("a.rs")).unwrap();
    fs::create_dir(root.join("a.rs")).unwrap();
    let result = run(
        root,
        &["approve", "--review-id", token, "--reason", "Reviewed"],
        2,
    );
    assert_eq!(result["status"], "stale_review");
}

#[test]
fn incomplete_baseline_can_be_retried_without_losing_existing_approvals() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    run(root, &["init"], 0);
    write(root, "approved.rs", 350);
    run(root, &["approve", "approved.rs", "--reason", "Reviewed"], 0);
    let book = root.join(".sizecheck/approvals.toml");
    let before = fs::read(&book).unwrap();
    write(root, "new.rs", 500);
    fs::write(root.join("legacy.rs"), [0xff]).unwrap();
    let failed = run(root, &["baseline"], 2);
    assert_eq!(failed["status"], "incomplete");
    assert_eq!(failed["changes_saved"], false);
    assert_eq!(fs::read(&book).unwrap(), before);
    write(root, "legacy.rs", 3);
    let retry = run(root, &["baseline"], 0);
    assert_eq!(retry["changes_saved"], true);
    let list = run(root, &["list-approvals"], 0);
    assert_eq!(list["approvals"][0]["origin"], "human");
    assert_eq!(list["approvals"][1]["origin"], "baseline");
}

#[test]
fn an_incomplete_check_saves_only_verified_reductions() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    run(root, &["init"], 0);
    write(root, "a.rs", 450);
    write(root, "b.rs", 500);
    run(root, &["baseline"], 0);
    write(root, "a.rs", 400);
    fs::write(root.join("b.rs"), [0xff]).unwrap();
    let result = run(root, &["check"], 2);
    assert_eq!(result["changes_saved"], true);
    write(root, "a.rs", 420);
    write(root, "b.rs", 500);
    let next = run(root, &["check", "--strict"], 1);
    assert_eq!(next["summary"]["approved"], 1);
    assert_eq!(next["findings"][0]["ceiling"], 400);
}
