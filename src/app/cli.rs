use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::{Args, Parser, Subcommand, ValueEnum, error::ErrorKind};
use serde_json::{Value, json};

use super::{
    Caller, invoke, mcp,
    request::{CheckRequest, DiffRequest, ListRequest, Request, path_scope},
    root,
};
use crate::features::files::Scope;

mod approve;
mod output;
use approve::ApproveArgs;

#[derive(Parser)]
#[command(version, about = "Check file sizes and review growth")]
struct Cli {
    /// Project root. Defaults to the project containing the working directory.
    #[arg(long, global = true)]
    root: Option<PathBuf>,
    /// Print machine-readable results.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check the project or a selected scope.
    Check(CheckArgs),
    /// Compare file sizes and policy between Git revisions or with local changes.
    Diff {
        /// Reference branch or commit. Defaults to HEAD for local comparisons.
        #[arg(long, required_unless_present_any = ["staged", "worktree"])]
        base: Option<String>,
        /// Commit to review. Defaults to HEAD.
        #[arg(long, conflicts_with_all = ["staged", "worktree"])]
        target: Option<String>,
        /// Start the comparison at the specified base commit.
        #[arg(long, conflicts_with_all = ["staged", "worktree"])]
        exact: bool,
        /// Compare the reference commit with the Git index.
        #[arg(long, conflicts_with = "worktree")]
        staged: bool,
        /// Compare the reference commit with the working tree.
        #[arg(long)]
        worktree: bool,
        /// Also list files that gained code lines, including new files.
        #[arg(long)]
        growth: bool,
        /// Exit with code 1 for new or worsened findings.
        #[arg(long)]
        strict: bool,
    },
    /// Show which rule and exception apply to a file.
    Explain { path: String },
    /// Show how many code lines a file can gain before it needs review.
    Budget { path: String },
    /// Keep a file at its reviewed size.
    Approve(ApproveArgs),
    /// Withdraw the size exception for a file.
    Revoke { path: String },
    /// List reviewed approvals and baseline entries.
    ListApprovals {
        #[arg(long)]
        origin: Option<String>,
        #[arg(long)]
        min_lines: Option<u64>,
        #[arg(long)]
        max_lines: Option<u64>,
    },
    /// Diagnose configuration, approval and cache issues.
    Doctor,
    /// Show available profiles and their configured project roots.
    Profiles,
    /// Initialize project data.
    Init {
        /// Select rust, nextjs, unity, a custom profile, or none. Detect on first init if omitted.
        #[arg(long)]
        profile: Option<String>,
        /// Also register the server with Codex in this project.
        #[arg(long)]
        codex: bool,
    },
    /// Record the initial sizes of existing oversized files.
    Baseline {
        /// Replace the existing baseline after interactive confirmation.
        #[arg(long)]
        replace: bool,
    },
    /// Register the MCP server with a client.
    Setup {
        #[arg(value_enum)]
        client: Client,
        /// Update the user configuration.
        #[arg(long)]
        global: bool,
        /// Show the proposed change.
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove the MCP server registration from a client.
    Unsetup {
        #[arg(value_enum)]
        client: Client,
        /// Update the user configuration.
        #[arg(long)]
        global: bool,
    },
    /// Run the MCP server over standard input and output.
    Serve,
}

#[derive(Clone, ValueEnum)]
enum Client {
    Codex,
}

#[derive(Args)]
struct CheckArgs {
    /// Files and directories relative to the project root.
    #[arg(conflicts_with_all = ["changed", "staged"])]
    paths: Vec<String>,
    /// Check changed and new working tree files relative to Git HEAD.
    #[arg(long, conflicts_with = "staged")]
    changed: bool,
    /// Check staged file contents without writing project data.
    #[arg(long)]
    staged: bool,
    /// Leave approvals and the local cache untouched.
    #[arg(long)]
    read_only: bool,
    /// Recount even if the cached measurement matches.
    #[arg(long)]
    no_cache: bool,
    /// Exit with code 1 if any files need review.
    #[arg(long)]
    strict: bool,
    /// Maximum number of findings to show.
    #[arg(long)]
    limit: Option<usize>,
    /// Number of findings to skip.
    #[arg(long)]
    offset: Option<usize>,
    /// Omit individual findings.
    #[arg(long)]
    summary_only: bool,
}

pub async fn run() -> Result<u8> {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            let help = matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            );
            error.print()?;
            return Ok(if help { 0 } else { 2 });
        }
    };
    let root = root(cli.root)?;
    if matches!(cli.command, Command::Serve) {
        mcp::serve(root).await?;
        return Ok(0);
    }

    let (mut request, strict) = cli.command.request()?;
    let result = invoke_cli(&root, &mut request, cli.json)?;
    if cli.json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        output::print(&request, &result)?;
    }
    Ok(exit_status(&result, strict))
}

impl Command {
    fn request(self) -> Result<(Request, bool)> {
        let request = match self {
            Self::Diff {
                base,
                target,
                exact,
                staged,
                worktree,
                growth,
                strict,
            } => {
                let request = DiffRequest::new(base, target, exact, staged, worktree, growth)?;
                return Ok((Request::Diff(request), strict));
            }
            Self::Check(args) => {
                let scope = if args.staged {
                    Scope::Staged
                } else if args.changed {
                    Scope::Changed
                } else if args.paths.is_empty() {
                    Scope::Project
                } else {
                    path_scope(args.paths)?
                };
                let request = Request::Check(CheckRequest {
                    scope,
                    no_cache: args.no_cache,
                    read_only: args.read_only,
                    limit: args.limit.unwrap_or(CheckRequest::default().limit),
                    offset: args.offset.unwrap_or_default(),
                    summary_only: args.summary_only,
                });
                return Ok((request, args.strict));
            }
            Self::Explain { path } => Request::Explain {
                path: required(path, "path")?,
            },
            Self::Budget { path } => Request::Budget {
                path: required(path, "path")?,
            },
            Self::Approve(args) => Request::Approve(args.request()?),
            Self::Revoke { path } => Request::Revoke {
                path: required(path, "path")?,
            },
            Self::ListApprovals {
                origin,
                min_lines,
                max_lines,
            } => Request::ListApprovals(ListRequest::new(origin, min_lines, max_lines)?),
            Self::Doctor => Request::Doctor,
            Self::Profiles => Request::Profiles,
            Self::Init { codex, profile } => Request::Init {
                codex,
                profile,
                confirmed: false,
            },
            Self::Baseline { replace } => Request::Baseline {
                replace,
                confirmed: false,
            },
            Self::Setup {
                client: Client::Codex,
                global,
                dry_run,
            } => Request::Setup {
                global,
                dry_run,
                confirmed: false,
            },
            Self::Unsetup {
                client: Client::Codex,
                global,
            } => Request::Unsetup { global },
            Self::Serve => unreachable!("serve has a separate entry point"),
        };
        Ok((request, false))
    }
}

fn required(value: String, name: &str) -> Result<String> {
    ensure!(!value.trim().is_empty(), "Provide a nonempty '{name}'.");
    Ok(value)
}

fn invoke_cli(root: &Path, request: &mut Request, json_output: bool) -> Result<Value> {
    let result = invoke(root, request, Caller::Cli)?;
    if result["status"] != "confirmation_required" || json_output || !io::stdin().is_terminal() {
        return Ok(result);
    }

    let message = result["message"]
        .as_str()
        .unwrap_or("This change requires confirmation.");
    eprintln!("{message}");
    if let Some(preview) = result.get("preview") {
        let preview = preview
            .as_str()
            .map_or_else(|| preview.to_string(), str::to_owned);
        eprintln!("{preview}");
    }
    eprint!("Apply this change? [y/N] ");
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .context("Cannot read confirmation")?;
    if matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        match request {
            Request::Init { confirmed, .. }
            | Request::Baseline { confirmed, .. }
            | Request::Setup { confirmed, .. } => *confirmed = true,
            _ => unreachable!("only initialization, baseline, and setup may ask for confirmation"),
        }
        return invoke(root, request, Caller::Cli);
    }
    Ok(json!({ "status": "cancelled", "message": "No changes applied." }))
}

fn exit_status(result: &Value, strict: bool) -> u8 {
    match result["status"].as_str() {
        Some("error" | "stale_review" | "incomplete" | "confirmation_required") => 2,
        Some("review_required") if strict => 1,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::request::DiffTarget;

    #[test]
    fn local_diffs_default_to_head_and_reject_commit_target_flags() {
        let cli = Cli::try_parse_from(["sizecheck", "diff", "--staged"]).unwrap();
        let (Request::Diff(request), _) = cli.command.request().unwrap() else {
            panic!("expected a diff request");
        };
        assert_eq!(request.base, "HEAD");
        assert!(matches!(request.target, DiffTarget::Staged));

        for flags in [
            &["--worktree", "--staged"][..],
            &["--worktree", "--exact"],
            &["--staged", "--target", "HEAD"],
            &["--target", "HEAD"],
        ] {
            let args = ["sizecheck", "diff"]
                .into_iter()
                .chain(flags.iter().copied());
            assert!(Cli::try_parse_from(args).is_err(), "{flags:?}");
        }
    }

    #[test]
    fn strict_mode_distinguishes_findings_from_incomplete_checks() {
        let findings = json!({ "status": "review_required" });
        assert_eq!(exit_status(&findings, false), 0);
        assert_eq!(exit_status(&findings, true), 1);
        assert_eq!(exit_status(&json!({ "status": "incomplete" }), true), 2);
    }
}
