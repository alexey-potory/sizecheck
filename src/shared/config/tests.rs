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
            config.size_rule(path, true).unwrap().unwrap().threshold,
            threshold,
            "{path}"
        );
    }
    assert!(
        config
            .size_rule("src/tests/generated/parser.rs", true)
            .unwrap()
            .is_none()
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
