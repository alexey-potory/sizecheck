use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn invoke(root: &Path, args: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_sizecheck"))
        .env("CODEX_HOME", root.join("user codex"))
        .current_dir(root)
        .arg("--root")
        .arg(root)
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_setup_is_scoped_and_repeatable() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let user = root.join("user codex/config.toml");
    let local = root.join(".codex/config.toml");
    invoke(root, &["setup", "codex", "--dry-run"], 0);
    assert!(!local.exists());
    invoke(root, &["setup", "codex", "--global"], 0);
    let global = fs::read_to_string(&user).unwrap();
    assert!(!local.exists());
    assert!(global.contains("[mcp_servers.sizecheck]"));
    invoke(root, &["init", "--codex"], 0);
    assert!(local.is_file());
    assert!(root.join(".sizecheck/config.toml").is_file());
    let result = invoke(root, &["setup", "codex"], 0);
    assert_eq!(result["changed"], false);
    invoke(root, &["unsetup", "codex"], 0);
    assert_eq!(fs::read_to_string(&user).unwrap(), global);
    assert!(!fs::read_to_string(&local).unwrap().contains("sizecheck"));
    invoke(root, &["unsetup", "codex", "--global"], 0);
    assert!(!fs::read_to_string(&user).unwrap().contains("sizecheck"));
    assert!(root.join(".sizecheck/approvals.toml").is_file());
}

#[test]
fn init_stops_before_writing_if_codex_requires_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join(".codex/config.toml");
    let original = "[mcp_servers.sizecheck]\ncommand = 'custom'\n";
    fs::create_dir(root.join(".codex")).unwrap();
    fs::write(&path, original).unwrap();
    let result = invoke(root, &["init", "--codex"], 2);
    assert_eq!(result["status"], "confirmation_required");
    assert_eq!(fs::read_to_string(path).unwrap(), original);
    assert!(!root.join(".sizecheck").exists());
}

#[test]
fn configuration_example_resolves_limits_and_returns_sorted_pages() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    invoke(root, &["init"], 0);
    let example = include_str!("../docs/usage.md")
        .split_once("```toml")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    fs::write(root.join(".sizecheck/config.toml"), example).unwrap();
    for folder in ["src", "tests", "vendor"] {
        fs::create_dir(root.join(folder)).unwrap()
    }
    for (name, lines) in [
        ("src/constants.rs", 790),
        ("tests/file.cs", 510),
        ("vendor/other.cs", 650),
        ("src/big.cs", 450),
        ("src/other.rs", 350),
    ] {
        fs::write(root.join(name), "print(0);\n".repeat(lines)).unwrap();
    }
    let first = invoke(root, &["check", "--limit", "1"], 0);
    assert_eq!(first["summary"]["review_required"], 3);
    assert_eq!(first["summary"]["warnings"], 1);
    assert_eq!(first["findings"][0]["path"], "src/big.cs");
    assert_eq!(first["findings"].as_array().unwrap().len(), 1);
    let third = invoke(root, &["check", "--limit", "1", "--offset", "2"], 0);
    assert_eq!(third["findings"][0]["path"], "tests/file.cs");
    assert_eq!(third["findings"][0]["threshold"], 500);
    let summary = invoke(root, &["check", "--summary-only"], 0);
    assert_eq!(summary["summary"]["review_required"], 3);
    assert!(summary.get("findings").is_none());
}

#[test]
fn init_detects_a_read_only_codex_configuration_before_creating_project_data() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let config = root.join(".codex/config.toml");
    fs::create_dir(root.join(".codex")).unwrap();
    fs::write(&config, "[agents]\n").unwrap();
    let original = fs::metadata(&config).unwrap().permissions();
    let mut permissions = original.clone();
    permissions.set_readonly(true);
    fs::set_permissions(&config, permissions).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_sizecheck"))
        .current_dir(root)
        .args(["init", "--codex"])
        .output()
        .unwrap();
    fs::set_permissions(&config, original).unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("config.toml"));
    assert!(!root.join(".sizecheck").exists());
    assert_eq!(fs::read_to_string(&config).unwrap(), "[agents]\n");
}
