mod check;
pub mod cli;
mod diff;
mod maintenance;
mod mcp;
mod request;
mod review;

use request::{CheckRequest, Request};

use crate::{
    features::{
        approvals::{self, Book, Mode},
        files::{self, Scope},
        setup,
    },
    shared::Config,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub fn root(explicit: Option<PathBuf>) -> Result<PathBuf> {
    let path = if let Some(path) = explicit {
        path
    } else {
        let cwd = std::env::current_dir().context("Cannot locate the current directory")?;
        cwd.ancestors()
            .find(|dir| dir.join(".sizecheck/config.toml").is_file())
            .map(Path::to_owned)
            .or_else(|| files::git_root(&cwd))
            .unwrap_or(cwd)
    };
    ensure!(
        path.is_dir(),
        "Project root '{}' must be a directory.",
        path.display()
    );
    std::path::absolute(&path)
        .with_context(|| format!("Cannot resolve project root '{}'", path.display()))
}

fn check_storage(root: &Path) -> Result<()> {
    for name in [
        ".sizecheck",
        ".sizecheck/config.toml",
        ".sizecheck/approvals.toml",
        ".sizecheck/local",
        ".sizecheck/local/write.lock",
        ".sizecheck/local/cache.sqlite",
        ".sizecheck/.gitignore",
    ] {
        files::safe_path(root, name)?;
    }
    Ok(())
}

pub fn human(root: &Path) -> Result<bool> {
    check_storage(root)?;
    Ok(Config::load(root)?.human)
}

#[derive(Clone, Copy, PartialEq)]
enum Caller {
    Cli,
    Mcp,
}

fn invoke(root: &Path, request: &Request, caller: Caller) -> Result<Value> {
    use Request::*;
    if !matches!(request, Setup { .. } | Unsetup { .. } | Diff(_)) {
        check_storage(root)?;
    }
    match request {
        Setup {
            global,
            dry_run,
            confirmed,
        } => {
            let action = if *dry_run {
                setup::Action::Preview
            } else {
                setup::Action::Register {
                    confirmed: *confirmed,
                }
            };
            setup::prepare(root, *global, action)?.apply()
        }
        Unsetup { global } => setup::prepare(root, *global, setup::Action::Remove)?.apply(),
        Init {
            codex,
            confirmed,
            profile,
        } => maintenance::init(root, *codex, *confirmed, profile.as_deref()),
        Profiles => Ok(Config::load(root)?.profiles()),
        Doctor => maintenance::doctor(root),
        Diff(args) => Ok(diff::run(root, args)),
        Check(args) => {
            let mode = if args.read_only
                || matches!(args.scope, Scope::Staged)
                || !root.join(".sizecheck/config.toml").try_exists()?
            {
                Mode::Preview
            } else {
                Mode::Update
            };
            with_book(root, Access::Check(mode), |config, book| {
                check::run(root, config, book, args, mode)
            })
        }
        Baseline { replace, confirmed } => {
            if *replace && !confirmed {
                return Ok(
                    json!({"status":"confirmation_required","message":"Replace all baseline entries with current sizes? Existing reviewed approvals will be preserved."}),
                );
            }
            with_book(root, Access::Check(Mode::Baseline), |config, book| {
                ensure!(
                    !book.baseline_created || *replace,
                    "Baseline already created. Use 'sizecheck baseline --replace' to request replacement."
                );
                let args = CheckRequest {
                    no_cache: true,
                    ..CheckRequest::default()
                };
                check::run(root, config, book, &args, Mode::Baseline)
            })
        }
        Explain { path } => with_book(root, Access::Inspect, |config, book| {
            review::explain(root, config, book, path)
        }),
        Budget { path } => with_book(root, Access::Inspect, |config, book| {
            review::budget(root, config, book, path)
        }),
        ListApprovals(args) => with_book(root, Access::Inspect, |config, book| {
            review::list(root, config, book, args)
        }),
        Approve(args) => with_book(root, Access::Manage(caller), |config, book| {
            let origin = match caller {
                Caller::Cli => "human",
                Caller::Mcp => "agent",
            };
            review::approve(root, config, book, args, origin)
        }),
        Revoke { path } => with_book(root, Access::Manage(caller), |config, book| {
            review::revoke(root, config, book, path)
        }),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Access {
    Inspect,
    Check(Mode),
    Manage(Caller),
}

fn with_book(
    root: &Path,
    access: Access,
    operation: impl FnOnce(&Config, &mut Book) -> Result<Value>,
) -> Result<Value> {
    let writable = !matches!(access, Access::Inspect | Access::Check(Mode::Preview));
    let agent = access == Access::Manage(Caller::Mcp);
    let denied = || {
        json!({
            "status":"error","code":"human_approval_required",
            "message":"Project policy requires approvals and revocations through the CLI."
        })
    };
    // Avoid creating local state for a rejected call. Reload under the lock before writing.
    if agent && Config::load(root)?.human {
        return Ok(denied());
    }
    if writable {
        ensure!(
            root.join(".sizecheck/config.toml").try_exists()?,
            "Run 'sizecheck init' before saving decisions in this project."
        );
    }
    let _guard = writable.then(|| approvals::lock(root)).transpose()?;
    let before_files = writable.then(|| project_files(root)).transpose()?;
    let config = Config::load(root)?;
    if agent && config.human {
        return Ok(denied());
    }
    let mut book = Book::load(root)?;
    for path in book.files.keys() {
        ensure!(
            files::safe_path(root, path)? == *path,
            "Invalid path '{path}' in approvals.toml."
        );
    }
    let before = writable.then(|| book.clone());
    let mut result = operation(&config, &mut book)?;
    let failed_baseline =
        access == Access::Check(Mode::Baseline) && result["status"] == "incomplete";
    let save = !failed_baseline && before.as_ref().is_some_and(|original| original != &book);
    if save {
        ensure!(
            Some(project_files(root)?) == before_files,
            "The project policy or approvals changed during the operation. Check the current branch and retry."
        );
        book.save(root)?;
    }
    if matches!(access, Access::Check(_)) {
        result["changes_saved"] = json!(save);
    }
    Ok(result)
}

// Editors and Git do not participate in the project write lock.
fn project_files(root: &Path) -> Result<[Option<blake3::Hash>; 2]> {
    let fingerprint = |name: &str| -> Result<_> {
        let path = root.join(".sizecheck").join(name);
        match std::fs::read(&path) {
            Ok(data) => Ok(Some(blake3::hash(&data))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("Cannot read '{}'", path.display())),
        }
    };
    Ok([fingerprint("config.toml")?, fingerprint("approvals.toml")?])
}
