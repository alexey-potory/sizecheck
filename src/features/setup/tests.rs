use super::*;
use tempfile::tempdir;

#[test]
fn setup_and_removal_preserve_other_settings_and_comments() {
    let root = tempdir().unwrap();
    let path = root.path().join(".codex/config.toml");
    let original = "# agent config\n[agents]\nenabled = true # keep\n\n[mcp_servers.other]\ncommand = \"other\"\n";
    fs::create_dir(path.parent().unwrap()).unwrap();
    fs::write(&path, original).unwrap();
    assert_eq!(
        run(root.path(), false, false, false, false).unwrap()["changed"],
        true
    );
    let configured = fs::read_to_string(&path).unwrap();
    assert!(configured.contains("# agent config\n[agents]\nenabled = true # keep"));
    assert!(configured.contains("[mcp_servers.other]\ncommand = \"other\""));
    assert!(configured.contains(REGISTRATION));
    assert_eq!(
        run(root.path(), false, false, false, false).unwrap()["changed"],
        false
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), configured);
    assert_eq!(
        run(root.path(), true, false, false, false).unwrap()["changed"],
        true
    );
    assert_eq!(fs::read_to_string(&path).unwrap().trim(), original.trim());
}

#[test]
fn dry_run_and_conflicting_entry_leave_file_untouched() {
    let root = tempdir().unwrap();
    let path = root.path().join(".codex/config.toml");
    assert_eq!(edit(&path, false, true, false).unwrap()["dry_run"], true);
    assert!(!path.parent().unwrap().exists());
    fs::create_dir(path.parent().unwrap()).unwrap();
    let original =
        "mcp_servers = { sizecheck = { command = 'custom' }, other = { command = 'other' } }\n";
    fs::write(&path, original).unwrap();
    assert_eq!(
        edit(&path, false, false, false).unwrap()["status"],
        "confirmation_required"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    assert_eq!(edit(&path, false, false, true).unwrap()["changed"], true);
    let content = fs::read_to_string(&path).unwrap();
    assert!(content.contains("other = { command = 'other' }"));
    assert_eq!(edit(&path, false, false, false).unwrap()["changed"], false);
}

#[test]
fn invalid_toml_is_preserved() {
    let root = tempdir().unwrap();
    let path = root.path().join("config.toml");
    let original = "[broken";
    fs::write(&path, original).unwrap();
    assert!(edit(&path, false, false, false).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
}
