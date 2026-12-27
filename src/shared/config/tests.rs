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

#[test]
fn custom_profile_rules_are_relative_to_the_assigned_project() {
    let config = Config::parse(
        r#"
        [[projects]]
        path = "apps/site"
        profile = "frontend"

        [profiles.frontend]
        extends = "nextjs"
        [profiles.frontend.defaults]
        warn_at_percent = 80
        [profiles.frontend.extensions]
        TS = 360
        [profiles.frontend.files]
        "app/layout.tsx" = 500
        [[profiles.frontend.rules]]
        pattern = "app/**"
        max_lines = 410
        [profiles.frontend.ignore]
        patterns = ["mocks/**"]

        [extensions]
        ts = 390
        [files]
        "apps/site/app/page.tsx" = 420
    "#,
    )
    .unwrap();
    for (path, threshold, origin) in [
        ("apps/site/app/layout.tsx", 500, Some("frontend")),
        ("apps/site/app/page.tsx", 420, None),
        ("apps/site/app/loading.tsx", 410, Some("frontend")),
        ("apps/site/app/helpers.ts", 390, None),
        ("apps/site/other.js", 300, Some("nextjs")),
        ("apps/other/app/layout.tsx", 300, None),
    ] {
        let rule = config.size_rule(path, true).unwrap().unwrap();
        assert_eq!(
            (rule.threshold, rule.profile.as_deref()),
            (threshold, origin),
            "{path}"
        );
    }
    assert_eq!(config.warn_at_percent("apps/site/app/page.tsx"), Some(80));
    assert_eq!(config.warn_at_percent("tools/deploy.ts"), None);
    for path in ["apps/site/.next/a.ts", "apps/site/mocks/a.ts"] {
        assert!(config.size_rule(path, true).unwrap().is_none());
    }
}

#[test]
fn directory_pruning_respects_nested_projects_and_exact_inclusions() {
    let config = Config::parse(
        r#"
        profile = "nextjs"
        [[projects]]
        path = "out/tools"
        profile = "none"
        [files]
        "node_modules/local/entry.ts" = 200
    "#,
    )
    .unwrap();
    for directory in ["out", "out/tools", "node_modules", "node_modules/local"] {
        assert!(!config.skips_directory(directory), "{directory}");
    }
    for directory in ["node_modules/vendor", "out/generated", ".next", "app/.next"] {
        assert!(config.skips_directory(directory), "{directory}");
    }
    assert!(
        config
            .size_rule("out/tools/example.rs", true)
            .unwrap()
            .is_some()
    );
}

#[test]
fn invalid_profiles_and_ambiguous_scopes_are_rejected() {
    for text in [
        "profile = 'unknown'",
        "[profiles.rust]",
        "[profiles.none]",
        "[profiles.local]\nextends = 'missing'",
        "[profiles.local.defaults]\nwarn_at_percent = 101",
        "[profiles.local.approval]\nmode = 'agent'",
        "[[projects]]\npath = '../outside'\nprofile = 'rust'",
        "[[projects]]\npath = 'site'\nprofile = 'missing'",
        "projects = [{path='src',profile='rust'},{path='src',profile='unity'}]",
    ] {
        assert!(Config::parse(text).is_err(), "{text}");
    }
}
