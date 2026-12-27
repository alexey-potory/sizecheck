use super::*;

#[test]
fn ignore_then_file_then_last_glob_then_extension_then_default() {
    let config = Config::parse(
        r#"
        [ignore]
        patterns = ["src/tests/generated/**"]
        [extensions]
        RS = 350
        [files]
        "src/tests/parser.rs" = 800
        "src/tests/generated/parser.rs" = 900
        [[rules]]
        pattern = "src/**"
        max_lines = 400
        [[rules]]
        pattern = "src/tests/**"
        max_lines = 600
    "#,
    )
    .unwrap();
    for (path, threshold) in [
        ("src/tests/parser.rs", 800),
        ("src/tests/storage.rs", 600),
        ("src/main.rs", 400),
        ("tools/check.RS", 350),
        ("tools/check.py", 300),
    ] {
        assert_eq!(
            config.rule(path).unwrap().unwrap().threshold,
            threshold,
            "{path}"
        );
    }
    assert!(
        config
            .rule("src/tests/generated/parser.rs")
            .unwrap()
            .is_none()
    );
}

#[test]
fn known_source_is_eligible_and_exact_rules_can_enable_documentation() {
    let config = Config::parse(
        r#"
        [files]
        "docs/example.unknown" = 24
        ".sizecheck/config.toml" = 50
    "#,
    )
    .unwrap();
    assert!(config.rule("tests/size.rs").unwrap().is_some());
    assert!(config.rule("README.md").unwrap().is_none());
    assert!(config.rule("docs/sample.rs").unwrap().is_none());
    assert!(config.rule("random.unknown").unwrap().is_none());
    assert!(config.rule(".sizecheck/config.toml").unwrap().is_none());
    assert_eq!(
        config
            .rule("docs/example.unknown")
            .unwrap()
            .unwrap()
            .threshold,
        24
    );
}

#[test]
fn invalid_config_reports_rule_context() {
    let error = Config::parse("[[rules]]\npattern = '['\nmax_lines = 300")
        .err()
        .expect("invalid pattern");
    assert!(error.to_string().contains("Invalid glob pattern '['"));
    assert!(Config::parse("[approval]\nmode = 'other'").is_err());
    assert!(Config::parse("[defaults]\nwarn_at_percent = 101").is_err());
}
