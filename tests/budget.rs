mod mcp_support;

use mcp_support::McpClient;
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn cli(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sizecheck"));
    command.current_dir(root).arg("--root").arg(root).args(args);
    command
}

fn run(root: &Path, args: &[&str]) -> Value {
    let output = cli(root, args).arg("--json").output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn write_code(root: &Path, lines: usize) {
    fs::write(root.join("parser.rs"), "fn parse() {}\n".repeat(lines)).unwrap();
}

fn git(root: &Path, args: &[&str]) {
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
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn budget_reports_headroom_from_the_current_ceiling_without_reducing_it() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write_code(root, 275);
    let budget = run(root, &["budget", "parser.rs"]);
    assert_eq!(
        budget,
        json!({
            "status":"ok","path":"parser.rs","read_only":true,"lines":275,
            "threshold":300,"ceiling":null,"limit":300,"remaining":25,"excess":0
        })
    );
    assert!(!root.join(".sizecheck").exists());
    run(root, &["init"]);
    write_code(root, 400);
    run(root, &["approve", "parser.rs", "--reason", "Reviewed."]);
    run(root, &["check"]);
    write_code(root, 350);
    let approvals = root.join(".sizecheck/approvals.toml");
    let saved = fs::read(&approvals).unwrap();
    let cache = root.join(".sizecheck/local/cache.sqlite");
    let cached = fs::read(&cache).unwrap();

    let budget = run(root, &["budget", "parser.rs"]);
    assert_eq!(budget["ceiling"], 400);
    assert_eq!(budget["remaining"], 50);
    assert_eq!(fs::read(approvals).unwrap(), saved);
    assert_eq!(fs::read(cache).unwrap(), cached);

    write_code(root, 400);
    let budget = run(root, &["budget", "parser.rs"]);
    assert_eq!(budget["status"], "ok");
    assert_eq!(budget["remaining"], 0);
    assert_eq!(budget["excess"], 0);
}

#[test]
fn mcp_budget_reports_excess_when_a_stricter_rule_disables_an_approval() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    run(root, &["init"]);
    write_code(root, 350);
    run(root, &["approve", "parser.rs", "--reason", "Reviewed."]);
    fs::write(
        root.join(".sizecheck/config.toml"),
        "version = 1\n[files]\n\"parser.rs\" = 250\n",
    )
    .unwrap();
    let mut mcp = McpClient::start(root);
    let tools = mcp.request("tools/list", json!({}));
    assert!(
        tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "budget" && tool["annotations"]["readOnlyHint"] == true)
    );
    let response = mcp.call("budget", json!({"path":"parser.rs"}));
    assert_eq!(response["isError"], false, "{response}");
    assert_eq!(
        response["structuredContent"],
        json!({
            "status":"review_required","path":"parser.rs","read_only":true,"lines":350,
            "threshold":250,"ceiling":null,"limit":250,"remaining":0,"excess":100
        })
    );
}

#[test]
fn budget_resolves_an_exact_rename_without_moving_the_approval() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    git(root, &["init", "-q"]);
    run(root, &["init"]);
    write_code(root, 350);
    run(root, &["approve", "parser.rs", "--reason", "Reviewed."]);
    git(root, &["add", "--all"]);
    git(root, &["commit", "-qm", "Add approved parser"]);
    let approvals = root.join(".sizecheck/approvals.toml");
    let saved = fs::read(&approvals).unwrap();
    fs::rename(root.join("parser.rs"), root.join("renamed.rs")).unwrap();

    let budget = run(root, &["budget", "renamed.rs"]);
    assert_eq!(budget["status"], "ok");
    assert_eq!(budget["ceiling"], 350);
    assert_eq!(budget["remaining"], 0);
    assert_eq!(fs::read(approvals).unwrap(), saved);
}

#[test]
fn budget_distinguishes_ignored_files_from_missing_files() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write_code(root, 20);
    fs::write(root.join(".gitignore"), "parser.rs\n").unwrap();
    let ignored = run(root, &["budget", "parser.rs"]);
    assert_eq!(ignored["status"], "ignored");
    assert_eq!(ignored["read_only"], true);
    assert_eq!(ignored["exclusion"]["source"], "workspace");
    assert!(ignored.get("remaining").is_none());
    let missing = cli(root, &["budget", "missing.rs"]).output().unwrap();
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("missing.rs"));
    assert!(!root.join(".sizecheck").exists());
}
