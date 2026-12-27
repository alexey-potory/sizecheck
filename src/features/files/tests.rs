use super::*;
use std::process::Command;
use tempfile::tempdir;

fn collect(root: &Path, scope: &Scope) -> Result<Selection> {
    super::collect(root, scope, &Config::parse("")?)
}

#[test]
fn directory_scans_respect_only_ignores_inside_the_project() {
    let parent = tempdir().unwrap();
    let root = parent.path().join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(parent.path().join(".gitignore"), "*.rs\n").unwrap();
    fs::write(root.join(".gitignore"), "src/ignore.rs\n").unwrap();
    fs::write(root.join("src/include.rs"), "fn main() {}\n").unwrap();
    fs::write(root.join("src/ignore.rs"), "fn main() {}\n").unwrap();
    fs::write(root.join("outside.rs"), "fn main() {}\n").unwrap();
    let paths = collect(&root, &Scope::Paths(vec!["src".into()]))
        .unwrap()
        .paths;
    assert_eq!(paths, ["src/include.rs"]);
    assert!(
        collect(&root, &Scope::Project)
            .unwrap()
            .paths
            .contains(&"outside.rs".into())
    );
}

fn git(root: &Path, args: &[&str]) {
    let result = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("Git is available on PATH");
    assert!(
        result.status.success(),
        "Git failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
}

fn init(root: &Path) {
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "test@example.com"]);
    git(root, &["config", "user.name", "Sizecheck Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "core.autocrlf", "false"]);
}

#[test]
fn respects_nested_ignore_rules_when_selecting_paths() {
    let root = tempdir().unwrap();
    let root = root.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join(".gitignore"), "*.rs\n").unwrap();
    fs::write(root.join("src/.gitignore"), "!keep.rs\n").unwrap();
    fs::write(root.join("src/keep.rs"), "fn main() {}\n").unwrap();
    fs::write(root.join("src/ignore.rs"), "fn main() {}\n").unwrap();
    let selected = collect(
        root,
        &Scope::Paths(vec![
            "src".to_owned(),
            "src/ignore.rs".to_owned(),
            "missing.txt".to_owned(),
        ]),
    )
    .unwrap();
    assert_eq!(selected.paths, ["src/.gitignore", "src/keep.rs"]);
    assert_eq!(selected.errors.len(), 1);
    assert!(selected.errors[0].contains("missing.txt"));
    assert!(gitignored(root, "src/ignore.rs").unwrap());
    assert!(!gitignored(root, "src/keep.rs").unwrap());
}

#[test]
fn project_scope_keeps_hidden_source_and_excludes_internal_paths() {
    let root = tempdir().unwrap();
    let root = root.path();
    fs::create_dir(root.join(".sizecheck")).unwrap();
    fs::write(root.join(".sizecheck/config.toml"), "").unwrap();
    fs::write(root.join(".hidden.rs"), "fn main() {}\n").unwrap();
    assert_eq!(
        collect(root, &Scope::Project).unwrap().paths,
        [".hidden.rs"]
    );
    assert!(safe_path(root, "../other.rs").is_err());
}

#[test]
fn staged_scope_reads_index_bytes_even_if_worktree_has_other_content() {
    let root = tempdir().unwrap();
    let root = root.path();
    init(root);
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src/a.rs"), "staged\n").unwrap();
    git(root, &["add", "--", "src/a.rs"]);
    fs::write(root.join("src/a.rs"), "working tree\n").unwrap();
    fs::write(root.join("src/new.rs"), "untracked\n").unwrap();
    assert_eq!(
        collect(root, &Scope::Changed).unwrap().paths,
        ["src/a.rs", "src/new.rs"]
    );
    let staged = collect(root, &Scope::Staged).unwrap();
    assert_eq!(staged.paths, ["src/a.rs"]);
    let mut source = staged.into_source(root);
    assert_eq!(source.read("src/a.rs", None).unwrap(), b"staged\n");
    let subtree_root = root.join("src");
    let subtree = collect(&subtree_root, &Scope::Staged).unwrap();
    assert_eq!(subtree.paths, ["a.rs"]);
    assert_eq!(
        subtree
            .into_source(&subtree_root)
            .read("a.rs", None)
            .unwrap(),
        b"staged\n"
    );
    fs::write(root.join(".gitignore"), "src/a.rs\n").unwrap();
    assert_eq!(collect(root, &Scope::Staged).unwrap().paths, ["src/a.rs"]);
    git(root, &["add", "--", "src/a.rs"]);
    assert_eq!(source.read("src/a.rs", None).unwrap(), b"staged\n");
}

#[test]
fn staged_source_looks_up_unchanged_files_in_the_pinned_index() {
    let root = tempdir().unwrap();
    let root = root.path();
    init(root);
    fs::write(root.join("a.rs"), "tracked\n").unwrap();
    git(root, &["add", "--", "a.rs"]);
    git(root, &["commit", "-qm", "Add source"]);

    fs::write(root.join("changed.rs"), "new\n").unwrap();
    git(root, &["add", "--", "changed.rs"]);
    let staged = collect(root, &Scope::Staged).unwrap();
    assert_eq!(staged.paths, ["changed.rs"]);
    git(root, &["rm", "--", "a.rs"]);
    fs::write(root.join("b.rs"), "untracked\n").unwrap();
    let source = staged.into_source(root);
    assert!(source.exists("a.rs").unwrap());
    assert!(!source.exists("b.rs").unwrap());
}

#[test]
fn only_an_unambiguous_exact_rename_transfers_approval() {
    let root = tempdir().unwrap();
    let root = root.path();
    init(root);
    fs::write(root.join("old.rs"), "fn old() {}\n").unwrap();
    git(root, &["add", "--", "old.rs"]);
    git(root, &["commit", "-qm", "Add source"]);
    fs::copy(root.join("old.rs"), root.join("new.rs")).unwrap();
    assert!(working_renames(root, |_| true).unwrap().is_empty());
    fs::remove_file(root.join("old.rs")).unwrap();
    assert_eq!(
        working_renames(root, |_| true).unwrap(),
        [(
            "old.rs".to_owned(),
            "new.rs".to_owned(),
            blake3::hash(b"fn old() {}\n").to_hex().to_string(),
        )]
    );
    fs::copy(root.join("new.rs"), root.join("second.rs")).unwrap();
    assert!(working_renames(root, |_| true).unwrap().is_empty());
}
