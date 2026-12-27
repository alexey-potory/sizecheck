use serde_json::Value;
use std::{fs, path::Path, process::Command};

#[path = "git/cache.rs"]
mod cache;
mod mcp_support;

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
    check(root, &["init"], 0);
    let first = check(root, &["check", "parser.rs"], 0);
    assert_eq!(first["summary"]["cached"], 0);

    let staged = check(root, &["check", "--staged", "--strict"], 1);
    assert_eq!(staged["findings"][0]["lines"], 500);
    assert_eq!(staged["findings"][0]["previous_lines"], Value::Null);
    assert_eq!(staged["summary"]["cached"], 0);
    let worktree = check(root, &["check", "--changed", "--strict"], 0);
    assert_eq!(worktree["summary"]["checked"], 1);
    assert_eq!(worktree["summary"]["cached"], 1);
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

#[test]
fn staged_rules_read_the_first_pattern_of_a_utf8_bom_file() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    init(root);
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join(".gitignore"), "*.rs\n").unwrap();
    fs::write(root.join("src/.gitignore"), "\u{feff}!large.rs\n").unwrap();
    write_code(root, "src/large.rs", 500);
    git(root, &["add", "--", ".gitignore", "src"]);
    fs::write(root.join("src/.gitignore"), "*.rs\n").unwrap();

    let result = check(root, &["check", "--staged", "--strict"], 1);
    assert_eq!(result["findings"][0]["path"], "src/large.rs");
    assert_eq!(result["findings"][0]["lines"], 500);
}

#[test]
fn exact_staged_rename_keeps_coverage_from_the_index_without_writing() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    init(root);
    check(root, &["init"], 0);
    write_code(root, "old.rs", 500);
    check(root, &["approve", "old.rs", "--reason", "Reviewed."], 0);
    git(root, &["add", "--", "old.rs", ".sizecheck"]);
    git(root, &["commit", "-qm", "Add reviewed file"]);
    let approvals = root.join(".sizecheck/approvals.toml");
    let saved = fs::read(&approvals).unwrap();
    git(root, &["mv", "old.rs", "new.rs"]);
    write_code(root, "new.rs", 700);
    write_code(root, "old.rs", 33);

    let result = check(root, &["check", "--staged", "--strict"], 0);
    assert_eq!(result["summary"]["approved"], 1);
    assert_eq!(result["changes"][0]["action"], "renamed");
    assert_eq!(result["read_only"], true);
    assert_eq!(fs::read(&approvals).unwrap(), saved);
    assert!(!root.join(".sizecheck/local/cache.sqlite").exists());
}

#[test]
fn staged_rename_with_two_matching_destinations_leaves_both_for_review() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    init(root);
    check(root, &["init"], 0);
    write_code(root, "old.rs", 500);
    check(root, &["approve", "old.rs", "--reason", "Reviewed."], 0);
    git(root, &["add", "--", "old.rs", ".sizecheck"]);
    git(root, &["commit", "-qm", "Add reviewed file"]);
    git(root, &["mv", "old.rs", "first.rs"]);
    fs::copy(root.join("first.rs"), root.join("second.rs")).unwrap();
    git(root, &["add", "--", "second.rs"]);
    fs::remove_file(root.join("second.rs")).unwrap();

    let result = check(root, &["check", "--staged", "--strict"], 1);
    assert_eq!(result["summary"]["approved"], 0);
    assert_eq!(result["summary"]["review_required"], 2);
}

#[test]
fn case_only_rename_moves_the_approval_to_the_disk_spelling() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    init(root);
    check(root, &["init"], 0);
    write_code(root, "old.rs", 500);
    check(root, &["approve", "old.rs", "--reason", "Reviewed."], 0);
    git(root, &["add", "--", "old.rs", ".sizecheck"]);
    git(root, &["commit", "-qm", "Add reviewed file"]);
    git(root, &["mv", "old.rs", "OLD.rs"]);

    let result = check(root, &["check", "--changed", "--strict"], 0);
    assert_eq!(result["changes"][0]["action"], "renamed");
    assert_eq!(result["changes"][0]["path"], "OLD.rs");
    assert_eq!(
        check(root, &["list-approvals"], 0)["approvals"][0]["path"],
        "OLD.rs"
    );
}

#[test]
fn approval_accepts_the_preview_of_a_rename_and_retires_the_old_key() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    init(root);
    check(root, &["init"], 0);
    write_code(root, "old.rs", 500);
    check(root, &["approve", "old.rs", "--reason", "One parser"], 0);
    git(root, &["add", "old.rs", ".sizecheck"]);
    git(root, &["commit", "-qm", "Initial"]);
    write_code(root, "old.rs", 450);
    check(root, &["check"], 0);
    write_code(root, "old.rs", 500);
    fs::rename(root.join("old.rs"), root.join("new.rs")).unwrap();
    let book = root.join(".sizecheck/approvals.toml");
    let before = fs::read(&book).unwrap();
    let preview = check(root, &["check", "--strict", "--read-only"], 1);
    let finding = &preview["findings"][0];
    assert_eq!(finding["ceiling"], 450);
    let explain = check(root, &["explain", "new.rs"], 0);
    assert_eq!(explain["excess"], 50);
    assert_eq!(explain["review_id"], finding["review_id"]);
    assert_eq!(fs::read(&book).unwrap(), before);
    check(
        root,
        &[
            "approve",
            "--review-id",
            finding["review_id"].as_str().unwrap(),
            "--reason",
            "Rechecked",
        ],
        0,
    );
    let list = check(root, &["list-approvals"], 0);
    assert_eq!(list["approvals"].as_array().unwrap().len(), 1);
    assert_eq!(list["approvals"][0]["path"], "new.rs");
}

#[test]
fn git_line_ending_conversion_preserves_an_exact_windows_rename() {
    for auto in [true, false] {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        init(root);
        if auto {
            git(root, &["config", "core.autocrlf", "true"]);
        } else {
            fs::write(root.join(".gitattributes"), "*.rs text eol=crlf\n").unwrap();
        }
        check(root, &["init"], 0);
        fs::write(root.join("old.rs"), "fn main() {}\r\n".repeat(450)).unwrap();
        check(root, &["approve", "old.rs", "--reason", "Reviewed."], 0);
        git(root, &["add", "."]);
        git(root, &["commit", "-qm", "Store normalized text"]);
        git(root, &["mv", "old.rs", "new.rs"]);
        let staged = check(root, &["check", "--staged", "--strict"], 0);
        assert_eq!(staged["summary"]["approved"], 1);
        let preview = check(root, &["check", "--read-only", "--strict"], 0);
        assert_eq!(preview["summary"]["approved"], 1);
        fs::write(root.join("new.rs"), "fn edit() {}\r\n".repeat(450)).unwrap();
        let changed = check(root, &["check", "--strict"], 1);
        assert_eq!(changed["summary"]["approved"], 0);
    }
}

#[test]
fn revoke_accepts_the_destination_of_an_uncommitted_rename() {
    for new_path in ["new.rs", "OLD.rs"] {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        init(root);
        check(root, &["init"], 0);
        write_code(root, "old.rs", 350);
        check(root, &["approve", "old.rs", "--reason", "Reviewed."], 0);
        git(root, &["add", "."]);
        git(root, &["commit", "-qm", "Initial"]);
        git(root, &["mv", "old.rs", new_path]);
        let result = check(root, &["revoke", new_path], 0);
        assert_eq!(result["revoked"], true, "rename destination {new_path}");
        assert_eq!(
            check(root, &["list-approvals"], 0)["approvals"],
            serde_json::json!([])
        );
    }
}
