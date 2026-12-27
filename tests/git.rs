use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("Git is installed");
    assert!(
        output.status.success(),
        "Git failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn init(root: &Path) {
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "test@example.com"]);
    git(root, &["config", "user.name", "Sizecheck Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "core.autocrlf", "false"]);
}

fn check(root: &Path, args: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_sizecheck"))
        .current_dir(root)
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn write_code(root: &Path, path: &str, lines: usize) {
    fs::write(root.join(path), "fn function() {}\n".repeat(lines)).unwrap();
}

#[test]
fn staged_check_uses_lines_prepared_for_commit() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    init(root);
    write_code(root, "parser.rs", 200);
    git(root, &["add", "--", "parser.rs"]);
    git(root, &["commit", "-qm", "Add parser"]);

    write_code(root, "parser.rs", 500);
    git(root, &["add", "--", "parser.rs"]);
    write_code(root, "parser.rs", 290);

    let staged = check(root, &["check", "--staged", "--strict"], 1);
    assert_eq!(staged["findings"][0]["lines"], 500);
    let worktree = check(root, &["check", "--changed", "--strict"], 0);
    assert_eq!(worktree["summary"]["checked"], 1);
    assert_eq!(worktree["status"], "ok");
}

#[test]
fn exact_rename_keeps_review_but_copy_needs_review() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    init(root);
    check(root, &["init"], 0);
    write_code(root, "before.rs", 500);
    let result = check(root, &["check"], 0);
    let review_id = result["findings"][0]["review_id"].as_str().unwrap();
    check(
        root,
        &[
            "approve",
            "--review-id",
            review_id,
            "--reason",
            "Cohesive test code.",
        ],
        0,
    );
    git(root, &["add", "--", "before.rs", ".sizecheck"]);
    git(root, &["commit", "-qm", "Add reviewed file"]);

    fs::rename(root.join("before.rs"), root.join("renamed.rs")).unwrap();
    let result = check(root, &["check", "--strict"], 0);
    assert_eq!(result["changes"][0]["action"], "renamed");
    assert_eq!(result["changes"][0]["path"], "renamed.rs");
    assert_eq!(result["summary"]["approved"], 1);

    fs::copy(root.join("renamed.rs"), root.join("copied.rs")).unwrap();
    let result = check(root, &["check", "--strict"], 1);
    assert_eq!(result["findings"][0]["path"], "copied.rs");
    assert_eq!(result["summary"]["review_required"], 1);
}
