use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn run(root: &Path, args: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_sizecheck"))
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
fn explicit_rules_enable_unknown_text_without_changing_known_language_counts() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    run(root, &["init"], 0);
    fs::create_dir(root.join("docs")).unwrap();
    for path in ["docs/example.cs", "docs/example.unknown"] {
        fs::write(root.join(path), "// comment\n\nclass Example {}\n").unwrap();
    }
    let defaults = run(root, &["check"], 0);
    assert_eq!(defaults["summary"]["checked"], 0);
    fs::write(
        root.join(".sizecheck/config.toml"),
        "[[rules]]\npattern = 'docs/**'\nmax_lines = 1\n",
    )
    .unwrap();

    let report = run(root, &["check", "--strict"], 1);
    assert_eq!(report["summary"]["checked"], 2);
    assert_eq!(report["summary"]["review_required"], 1);
    let finding = &report["findings"][0];
    assert_eq!(finding["path"], "docs/example.unknown");
    let text = run(root, &["explain", "docs/example.unknown"], 0);
    assert_eq!(text["language"], "Plain text");
    assert_eq!(text["lines"]["code"], 2);
    assert_eq!(text["review_id"], finding["review_id"]);
    let code = run(root, &["explain", "docs/example.cs"], 0);
    assert_eq!(code["lines"]["code"], 1);
    assert_eq!(code["lines"]["comments"], 1);
}

#[test]
fn a_block_comment_before_code_does_not_remove_an_approval() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    run(root, &["init"], 0);
    let fields = (0..300)
        .map(|index| format!("    int v{index};\n"))
        .collect::<String>();
    let class = format!("class Example {{\n{fields}}}\n");
    let path = root.join("Example.cs");
    fs::write(&path, &class).unwrap();
    run(
        root,
        &["approve", "Example.cs", "--reason", "Related fields."],
        0,
    );
    let with_comments = class
        .replace("    int v0;", "    /* Note\n     */ int v0;")
        .replace("    int v1;", "    /* Note\n     */ int v1;");
    fs::write(&path, with_comments).unwrap();

    let check = run(root, &["check", "--strict", "--no-cache"], 0);
    assert_eq!(check["summary"]["approved"], 1);
    assert_eq!(check["summary"]["changes"], 0);
    let explain = run(root, &["explain", "Example.cs"], 0);
    assert_eq!(explain["lines"]["code"], 302);
    assert_eq!(explain["lines"]["comments"], 2);
}

#[test]
fn whitespace_only_lines_are_blank_inside_and_outside_multiline_literals() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    run(root, &["init"], 0);
    fs::write(
        root.join(".sizecheck/config.toml"),
        "[defaults]\nmax_lines = 5\n",
    )
    .unwrap();
    fs::write(
        root.join("example.rs"),
        "fn main() {\n    let _ = r#\"\n\ncontent\n    \"#;\n\u{00a0}\n}\n",
    )
    .unwrap();

    let check = run(root, &["check", "--strict"], 0);
    assert_eq!(check["summary"]["checked"], 1);
    let explain = run(root, &["explain", "example.rs"], 0);
    assert_eq!(explain["lines"]["code"], 5);
    assert_eq!(explain["lines"]["blank"], 2);
    assert_eq!(explain["lines"]["total"], 7);
}
