use super::{check, git, init, mcp_support::McpClient, write_code};
use serde_json::{Value, json};
use std::{fs, path::Path, time::UNIX_EPOCH};

fn commit_all(root: &Path) {
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "Save project state"]);
}

#[test]
fn running_server_rechecks_head_after_the_first_commit() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    init(root);
    check(root, &["init"], 0);
    write_code(root, "large.rs", 301);
    let mut client = McpClient::start(root);
    let mut report = || client.call("check", json!({}))["structuredContent"].clone();
    assert_eq!(report()["findings"][0]["lines"], 301);
    assert_eq!(report()["findings"][0]["previous_lines"], 301);

    commit_all(root);
    let result = report();
    assert_eq!(result["summary"]["cached"], 1);
    assert_eq!(result["findings"][0]["previous_lines"], Value::Null);
    assert_eq!(report()["findings"][0]["previous_lines"], 301);
}

#[test]
fn rollback_rechecks_each_file_even_when_a_partial_check_already_ran() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    init(root);
    check(root, &["init"], 0);
    let reviewed = "reviewed.rs";
    let unreviewed = "unreviewed.rs";
    for path in [reviewed, unreviewed] {
        write_code(root, path, 400);
    }
    check(root, &["approve", reviewed, "--reason", "Reviewed."], 0);
    commit_all(root);
    let approvals = root.join(".sizecheck/approvals.toml");
    let original_approvals = fs::read(&approvals).unwrap();
    let original_size = fs::metadata(root.join(reviewed)).unwrap().len();

    let modified = UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let set_stamp = |path| {
        fs::File::options()
            .write(true)
            .open(root.join(path))
            .unwrap()
            .set_modified(modified)
            .unwrap();
    };
    for path in [reviewed, unreviewed] {
        let reduced = "fn function() {}\n".repeat(300) + &"// function() {}\n".repeat(100);
        fs::write(root.join(path), reduced).unwrap();
        assert_eq!(fs::metadata(root.join(path)).unwrap().len(), original_size);
    }
    commit_all(root);
    for path in [reviewed, unreviewed] {
        set_stamp(path);
    }
    check(root, &["check", "--strict"], 0);

    git(root, &["reset", "--hard", "HEAD~1"]);
    for path in [reviewed, unreviewed] {
        set_stamp(path);
    }
    let partial = check(root, &["check", reviewed, "--strict"], 0);
    assert_eq!(partial["summary"]["approved"], 1);
    assert_eq!(partial["changes_saved"], false);
    let report = check(root, &["check", "--strict"], 1);
    assert_eq!(report["summary"]["cached"], 1);
    assert_eq!(report["summary"]["approved"], 1);
    assert_eq!(report["findings"][0]["path"], unreviewed);
    assert_eq!(report["findings"][0]["lines"], 400);
    assert_eq!(report["findings"][0]["previous_lines"], Value::Null);
    assert_eq!(fs::read(approvals).unwrap(), original_approvals);
}

#[test]
fn a_new_commit_allows_matching_content_reuse_without_inheriting_history() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    init(root);
    check(root, &["init"], 0);
    write_code(root, "large.rs", 400);
    commit_all(root);
    check(root, &["check", "--strict"], 1);
    git(root, &["commit", "--allow-empty", "-qm", "Advance HEAD"]);

    let cache = root.join(".sizecheck/local/cache.sqlite");
    let original_cache = fs::read(&cache).unwrap();
    let preview = check(root, &["check", "--read-only", "--strict"], 1);
    assert_eq!(preview["summary"]["cached"], 1);
    assert_eq!(preview["findings"][0]["previous_lines"], Value::Null);
    assert_eq!(fs::read(cache).unwrap(), original_cache);

    let forced = check(root, &["check", "--no-cache", "--strict"], 1);
    assert_eq!(forced["summary"]["cached"], 0);
    assert_eq!(forced["findings"][0]["previous_lines"], Value::Null);
    let repeated = check(root, &["check", "--strict"], 1);
    assert_eq!(repeated["summary"]["cached"], 1);
    assert_eq!(repeated["findings"][0]["previous_lines"], 400);
}

#[test]
fn only_a_successful_full_writable_check_forgets_deleted_files() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    init(root);
    check(root, &["init"], 0);
    write_code(root, "deleted.rs", 400);
    write_code(root, "keep.rs", 1);
    commit_all(root);
    check(root, &["check"], 0);

    fs::remove_file(root.join("deleted.rs")).unwrap();
    check(root, &["check", "keep.rs"], 0);
    check(root, &["check", "--read-only"], 0);
    fs::write(root.join("invalid.rs"), [0xff]).unwrap();
    check(root, &["check"], 2);
    fs::remove_file(root.join("invalid.rs")).unwrap();
    write_code(root, "deleted.rs", 410);
    let preview = check(root, &["check", "--read-only", "--strict"], 1);
    assert_eq!(preview["findings"][0]["previous_lines"], 400);

    fs::remove_file(root.join("deleted.rs")).unwrap();
    check(root, &["check"], 0);
    write_code(root, "deleted.rs", 410);
    let report = check(root, &["check", "--strict"], 1);
    assert_eq!(report["findings"][0]["previous_lines"], Value::Null);
}
