mod mcp_support;

use mcp_support::McpClient;
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const CONFIG: &str = ".sizecheck/config.toml";
const EXE: &str = env!("CARGO_BIN_EXE_sizecheck");

fn invoke(root: &Path, args: &[&str], code: i32) -> Output {
    let output = Command::new(EXE)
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
        "{args:?}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn run(root: &Path, args: &[&str], code: i32) -> Value {
    serde_json::from_slice(&invoke(root, args, code).stdout).unwrap()
}

fn write(root: &Path, path: &str, content: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn write_code(root: &Path, path: &str) {
    write(root, path, &"call();\n".repeat(301));
}

fn explain(root: &Path, path: &str) -> Value {
    run(root, &["explain", path], 0)
}

#[test]
fn explicit_profiles_keep_the_default_limit_and_ignore_project_artifacts() {
    for (profile, source, artifacts) in [
        ("rust", "src/lib.rs", &["target/build.rs"][..]),
        (
            "nextjs",
            "app/page.tsx",
            &[
                ".next/build.ts",
                "node_modules/dependency.ts",
                "next-env.d.ts",
            ][..],
        ),
        (
            "unity",
            "Assets/Player.cs",
            &[
                "Library/Generated.cs",
                "Temp/Generated.cs",
                "Assets/Player.cs.meta",
            ][..],
        ),
    ] {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        run(root, &["init", "--profile", profile], 0);
        write_code(root, source);
        for path in artifacts {
            write_code(root, path);
            let result = explain(root, path);
            assert_eq!(result["status"], "ignored", "{path}");
            assert_eq!(result["profile"], profile, "{path}");
        }
        let result = explain(root, source);
        assert_eq!(result["profile"], profile);
        assert_eq!(result["rule"]["threshold"], 300);
        let check = run(root, &["check", "--strict"], 1);
        assert_eq!(check["summary"]["checked"], 1);
        assert_eq!(check["findings"][0]["path"], source);
        assert_eq!(check["findings"][0]["lines"], 301);
    }
}

#[test]
fn init_selects_a_profile_from_unambiguous_root_markers() {
    for (markers, profile) in [
        (&[("Cargo.toml", "[workspace]\n")][..], "rust"),
        (
            &[("package.json", r#"{"dependencies":{"next":"latest"}}"#)][..],
            "nextjs",
        ),
        (&[("next.config.js", "")][..], "nextjs"),
        (&[("next.config.mjs", "")][..], "nextjs"),
        (&[("next.config.ts", "")][..], "nextjs"),
        (
            &[
                ("Assets/Player.cs", ""),
                (
                    "ProjectSettings/ProjectVersion.txt",
                    "m_EditorVersion: 6000.0.0f1\n",
                ),
            ][..],
            "unity",
        ),
    ] {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        for (marker, content) in markers {
            write(root, marker, content);
        }
        run(root, &["init"], 0);
        write_code(root, "sample.rs");
        assert_eq!(explain(root, "sample.rs")["profile"], profile);
    }
}

#[test]
fn conflicting_markers_require_a_choice_and_none_disables_detection() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write(root, "Cargo.toml", "[workspace]\n");
    write(root, "next.config.ts", "");

    let failure = invoke(root, &["init"], 2);
    let diagnostic = String::from_utf8_lossy(&failure.stderr);
    for part in ["rust", "nextjs", "--profile"] {
        assert!(diagnostic.contains(part), "{diagnostic}");
    }
    assert!(!root.join(".sizecheck").exists());

    let failure = invoke(root, &["init", "--profile", "unknown"], 2);
    assert!(String::from_utf8_lossy(&failure.stderr).contains("unknown"));
    assert!(!root.join(".sizecheck").exists());

    run(root, &["init", "--profile", "none"], 0);
    write_code(root, "target/artifact.rs");
    let included = explain(root, "target/artifact.rs");
    assert_eq!(included["profile"], Value::Null);
    assert_eq!(included["rule"]["threshold"], 300);
    assert_eq!(included["status"], "review_required");
}

#[test]
fn reinitializing_preserves_the_config_after_project_markers_change() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    run(root, &["init", "--profile", "rust"], 0);
    let config = fs::read(root.join(CONFIG)).unwrap();
    write(root, "next.config.mjs", "");
    run(root, &["init"], 0);
    assert_eq!(fs::read(root.join(CONFIG)).unwrap(), config);
    write_code(root, "src/lib.rs");
    assert_eq!(explain(root, "src/lib.rs")["profile"], "rust");
}

#[test]
fn switching_and_disabling_profiles_preserves_existing_user_settings() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let original = "\u{feff}profile = 'rust' # root\n[extensions]\ncs = 424 # custom\n";
    write(root, CONFIG, original);
    invoke(root, &["init", "--profile", "unknown"], 2);
    assert_eq!(fs::read_to_string(root.join(CONFIG)).unwrap(), original);
    let changed = run(root, &["init", "--profile", "unity", "--codex"], 0);
    assert_eq!(changed["profile"], "unity");
    let config = fs::read_to_string(root.join(CONFIG)).unwrap();
    assert!(config.starts_with('\u{feff}') && config.contains("# root"));
    assert!(config.contains("cs = 424 # custom"));
    assert!(root.join(".codex/config.toml").is_file());
    write_code(root, "Library/test.cs");
    assert_eq!(explain(root, "Library/test.cs")["status"], "ignored");
    run(root, &["init", "--profile", "none"], 0);
    let result = explain(root, "Library/test.cs");
    assert!(result["profile"].is_null());
    assert_eq!(result["rule"]["threshold"], 424);
    let invalid = "[profile]\nname = 'do not overwrite'\n";
    write(root, CONFIG, invalid);
    invoke(root, &["init", "--profile", "rust"], 2);
    assert_eq!(fs::read_to_string(root.join(CONFIG)).unwrap(), invalid);
}

#[test]
fn the_nearest_configured_project_supplies_its_own_profile() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write(
        root,
        CONFIG,
        r#"
profile = "rust"

[[projects]]
path = "web/tools"
profile = "rust"

[[projects]]
path = "web"
profile = "nextjs"
"#,
    );
    for (path, profile, status) in [
        ("target/artifact.rs", "rust", "ignored"),
        ("web/.next/page.tsx", "nextjs", "ignored"),
        ("web/app/page.tsx", "nextjs", "review_required"),
        ("web/target/artifact.rs", "nextjs", "review_required"),
        ("web/tools/target/artifact.rs", "rust", "ignored"),
        ("web/tools/src/lib.rs", "rust", "review_required"),
        ("website/.next/page.tsx", "rust", "review_required"),
    ] {
        write_code(root, path);
        let result = explain(root, path);
        assert_eq!(result["profile"], profile, "{path}");
        assert_eq!(result["status"], status, "{path}");
    }
}

#[test]
fn a_local_file_rule_can_include_an_artifact_unless_locally_ignored() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write(
        root,
        CONFIG,
        r#"
profile = "rust"

[ignore]
patterns = ["target/ignored.rs"]

[files]
"target/ignored.rs" = 500
"target/included.rs" = 500
"#,
    );
    for path in ["target/ignored.rs", "target/included.rs"] {
        write_code(root, path);
    }
    let result = explain(root, "target/included.rs");
    assert_eq!(result["status"], "ok");
    assert_eq!(result["rule"]["threshold"], 500);
    assert_eq!(explain(root, "target/ignored.rs")["status"], "ignored");
    let report = run(root, &["check", "--strict"], 0);
    assert_eq!(report["summary"]["checked"], 1);
}

#[test]
fn documented_custom_profile_inherits_exclusions_and_reports_rule_sources() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let example = include_str!("../docs/profiles.md")
        .split_once("```toml")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    write(root, CONFIG, example);
    let listing = run(root, &["profiles"], 0);
    assert_eq!(listing["profile"], "rust");
    assert_eq!(listing["profiles"]["frontend"]["extends"], "nextjs");
    assert_eq!(listing["overrides"]["files"]["web/app/layout.tsx"], 400);
    for path in [
        "web/app/page.tsx",
        "web/app/layout.tsx",
        "web/.next/page.tsx",
    ] {
        write_code(root, path);
    }
    let page = explain(root, "web/app/page.tsx");
    assert_eq!(page["rule"]["profile"], "frontend");
    assert_eq!(page["rule"]["threshold"], 350);
    assert_eq!(page["warn_at_percent"], 90);
    let layout = explain(root, "web/app/layout.tsx");
    assert_eq!(layout["rule"]["threshold"], 400);
    assert_eq!(layout["rule"]["source"], "file");
    let ignored = explain(root, "web/.next/page.tsx");
    assert_eq!(ignored["exclusion"]["profile"], "nextjs");
    assert_eq!(ignored["exclusion"]["pattern"], "**/.next/**");
    assert_eq!(run(root, &["doctor"], 0)["status"], "ok");
}

#[test]
fn staged_cli_and_mcp_checks_apply_the_same_profile() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    run(root, &["init", "--profile", "nextjs"], 0);
    write_code(root, ".next/generated.ts");
    write_code(root, "app/page.tsx");
    for args in [
        &["init", "-q"][..],
        &["add", "--", ".next/generated.ts", "app/page.tsx"][..],
    ] {
        let result = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "git {args:?}\n{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let cli = run(root, &["check", "--staged", "--strict"], 1);
    let mut mcp = McpClient::start(root);
    let reply = mcp.call("check", json!({"scope":"staged"}));
    let check = &reply["structuredContent"];
    assert_eq!(check["status"], "review_required", "{reply}");
    assert_eq!(check["summary"]["checked"], 1);
    assert_eq!(check["findings"][0]["path"], "app/page.tsx");
    assert_eq!(cli, *check);
}
