use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

#[path = "diff/failures.rs"]
mod failures;
mod mcp_support;
use mcp_support::McpClient;

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .args([
            "-c",
            "user.name=Sizecheck Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.autocrlf=false",
        ])
        .args(args)
        .output()
        .expect("Git is installed");
    assert!(
        output.status.success(),
        "Git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

fn repository() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    dir
}

fn commit(root: &Path, message: &str) -> String {
    git(root, &["add", "--all"]);
    git(root, &["commit", "-qm", message]);
    git(root, &["rev-parse", "HEAD"])
}

fn code(root: &Path, path: &str, lines: usize) {
    let text = format!("const N: u32 = {lines};\n").repeat(lines);
    fs::write(root.join(path), text).unwrap();
}

fn sizecheck(root: &Path, args: &[&str], exit: i32) -> std::process::Output {
    let output = Command::new(env!("CARGO_BIN_EXE_sizecheck"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(exit),
        "sizecheck {args:?}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn diff(root: &Path, base: &str, args: &[&str], exit: i32) -> Value {
    let mut command = vec!["diff", "--base", base, "--json"];
    command.extend(args);
    serde_json::from_slice(&sizecheck(root, &command, exit).stdout).unwrap()
}

fn item<'a>(report: &'a Value, list: &str, path: &str) -> &'a Value {
    report[list]
        .as_array()
        .unwrap_or_else(|| panic!("Missing {list}: {report}"))
        .iter()
        .find(|item| item["path"] == path)
        .unwrap_or_else(|| panic!("Missing {path} in {list}: {report}"))
}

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
    assert_eq!(git(root, &["status", "--short"]), status_before);
    assert_eq!(
        fs::read(root.join(".sizecheck/local/cache.sqlite")).unwrap(),
        b"broken cache"
    );
}

#[test]
fn diff_classifies_changed_violations_and_pairs_a_unique_exact_rename() {
    let dir = repository();
    let root = dir.path();
    for (path, lines) in [
        ("worse.rs", 350),
        ("better.rs", 450),
        ("fixed.rs", 360),
        ("deleted.rs", 460),
        ("old.rs", 380),
        ("untouched.rs", 490),
        ("same.rs", 390),
    ] {
        code(root, path, lines);
    }
    let base = commit(root, "Oversized files");
    code(root, "worse.rs", 370);
    code(root, "better.rs", 430);
    code(root, "fixed.rs", 300);
    code(root, "added.rs", 510);
    fs::remove_file(root.join("deleted.rs")).unwrap();
    fs::rename(root.join("old.rs"), root.join("moved.rs")).unwrap();
    fs::write(root.join("same.rs"), "const M: u32 = 1;\n".repeat(390)).unwrap();
    let update = commit(root, "Update files");

    let report = diff(root, &base, &["--strict"], 1);
    for (path, change) in [
        ("added.rs", "new"),
        ("worse.rs", "worsened"),
        ("better.rs", "improved"),
        ("fixed.rs", "resolved"),
        ("deleted.rs", "resolved"),
        ("moved.rs", "unchanged"),
        ("same.rs", "unchanged"),
    ] {
        assert_eq!(item(&report, "findings", path)["change"], change);
    }
    assert_eq!(report["findings"].as_array().unwrap().len(), 7);
    assert_eq!(
        item(&report, "findings", "moved.rs")["previous_path"],
        "old.rs"
    );
    assert_eq!(
        item(&report, "findings", "deleted.rs")["after"],
        Value::Null
    );
    for (change, count) in [
        ("new", 1),
        ("worsened", 1),
        ("unchanged", 2),
        ("improved", 1),
        ("resolved", 2),
    ] {
        assert_eq!(report["summary"][change], count);
    }

    code(root, "worse.rs", 360);
    commit(root, "Shrink an existing violation");
    let report = diff(root, &update, &["--strict"], 0);
    assert_eq!(report["status"], "ok");
    assert_eq!(item(&report, "findings", "worse.rs")["change"], "improved");
}

#[test]
fn diff_reports_growth_hidden_by_thresholds_and_policy_changes_on_unchanged_files() {
    let dir = repository();
    let root = dir.path();
    let data = root.join(".sizecheck");
    fs::create_dir(&data).unwrap();
    fs::write(data.join("config.toml"), "version = 1\n").unwrap();
    code(root, "growing.rs", 290);
    code(root, "ignored.rs", 410);
    code(root, "approved.rs", 420);
    let base = commit(root, "Original policy");
    code(root, "growing.rs", 340);
    fs::write(
        data.join("config.toml"),
        "version = 1\n[files]\n\"growing.rs\" = 350\n",
    )
    .unwrap();
    fs::write(root.join(".gitignore"), "ignored.rs\n").unwrap();
    sizecheck(
        root,
        &["approve", "approved.rs", "--reason", "Reviewed."],
        0,
    );
    commit(root, "Relax threshold, ignore a file and record approval");
    let approval_bytes = fs::read(data.join("approvals.toml")).unwrap();

    let report = diff(root, &base, &["--strict"], 0);
    assert_eq!(report["status"], "ok");
    assert_eq!(report["summary"]["policy_changes"], 3);
    let growth = item(&report, "policy_changes", "growing.rs");
    assert_eq!(growth["before"]["lines"], 290);
    assert_eq!(growth["under_base_policy"]["excess"], 40);
    assert_eq!(growth["after"]["threshold"], 350);
    assert_eq!(growth["after"]["excess"], 0);
    let output = sizecheck(root, &["diff", "--base", &base], 0);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("growing.rs") && text.contains("40 over"),
        "{text}"
    );
    let ignored = item(&report, "policy_changes", "ignored.rs");
    assert_eq!(ignored["under_base_policy"]["excess"], 110);
    assert!(ignored["after"]["excess"].is_null());
    let approved = item(&report, "policy_changes", "approved.rs");
    assert_eq!(approved["approval"]["after"]["approved_by"], "human");
    assert_eq!(approved["approval"]["after"]["reason"], "Reviewed.");
    assert_eq!(approved["under_base_policy"]["excess"], 120);
    assert_eq!(approved["after"]["threshold"], 300);
    assert_eq!(approved["after"]["excess"], 0);
    assert_eq!(
        fs::read(data.join("approvals.toml")).unwrap(),
        approval_bytes
    );
}

#[test]
fn committed_profile_and_approval_mode_changes_apply_to_untouched_files() {
    let dir = repository();
    let root = dir.path();
    fs::create_dir(root.join(".sizecheck")).unwrap();
    fs::create_dir(root.join("target")).unwrap();
    code(root, "target/generated.rs", 320);
    code(root, "main.rs", 270);
    let base = commit(root, "Original files");
    fs::write(
        root.join(".sizecheck/config.toml"),
        "profile = 'rust'\n[defaults]\nmax_lines = 250\n[approval]\nmode = 'human'\n",
    )
    .unwrap();
    let target = commit(root, "Apply Rust policy");
    fs::write(root.join(".sizecheck/config.toml"), "").unwrap();
    commit(root, "Remove policy");
    let report = diff(root, &base, &["--target", &target, "--strict"], 1);
    assert_eq!(
        report["approval_mode"],
        json!({"before":"agent","after":"human"})
    );
    assert_eq!(report["summary"]["resolved"], 1);
    assert_eq!(report["summary"]["new"], 1);
    assert_eq!(item(&report, "findings", "main.rs")["after"]["excess"], 20);
    let ignored = item(&report, "policy_changes", "target/generated.rs");
    assert_eq!(ignored["effects"], json!(["ignored"]));
    assert!(report.get("growth").is_none());
}
