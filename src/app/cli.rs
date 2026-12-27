use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand, ValueEnum, error::ErrorKind};
use serde_json::{Value, json};

use super::{invoke, mcp, root};

mod output;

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
    /// Show which rule and exception apply to a file.
    Explain { path: String },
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
    /// Initialize project data.
    Init {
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

#[derive(Args)]
struct ApproveArgs {
    /// File to measure and approve. Use --review-id to approve a specific review.
    #[arg(required_unless_present_any = ["review_id", "batch"], conflicts_with_all = ["review_id", "batch"])]
    path: Option<String>,
    #[arg(long, conflicts_with = "batch")]
    review_id: Option<String>,
    #[arg(long, required_unless_present = "batch", conflicts_with = "batch")]
    reason: Option<String>,
    /// Read a JSON array of reviews with a review_id and reason for each file.
    #[arg(long)]
    batch: Option<PathBuf>,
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

    let (tool, args, strict) = cli.command.request(&root)?;
    let result = invoke_cli(&root, tool, args, cli.json)?;
    if cli.json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        output::print(tool, &result)?;
    }
    Ok(exit_status(&result, strict))
}

impl Command {
    fn request(self, root: &Path) -> Result<(&'static str, Value, bool)> {
        let (tool, args) = match self {
            Self::Check(args) => {
                let scope = if args.staged {
                    "staged"
                } else if args.changed {
                    "changed"
                } else if args.paths.is_empty() {
                    "project"
                } else {
                    "paths"
                };
                let request = json!({
                    "scope": scope, "paths": args.paths, "no_cache": args.no_cache,
                    "read_only": args.read_only || args.staged, "limit": args.limit,
                    "offset": args.offset, "summary_only": args.summary_only,
                });
                return Ok(("check", request, args.strict));
            }
            Self::Explain { path } => ("explain", json!({ "path": path })),
            Self::Approve(args) => ("approve", args.request(root)?),
            Self::Revoke { path } => ("revoke", json!({ "path": path })),
            Self::ListApprovals {
                origin,
                min_lines,
                max_lines,
            } => (
                "list_approvals",
                json!({ "origin": origin, "min_lines": min_lines, "max_lines": max_lines }),
            ),
            Self::Doctor => ("doctor", json!({})),
            Self::Init { codex } => ("init", json!({ "codex": codex })),
            Self::Baseline { replace } => ("baseline", json!({ "replace": replace })),
            Self::Setup {
                client: Client::Codex,
                global,
                dry_run,
            } => (
                "setup",
                json!({ "client": "codex", "global": global, "dry_run": dry_run }),
            ),
            Self::Unsetup {
                client: Client::Codex,
                global,
            } => ("unsetup", json!({ "client": "codex", "global": global })),
            Self::Serve => unreachable!("serve has a separate entry point"),
        };
        Ok((tool, args, false))
    }
}

impl ApproveArgs {
    fn request(self, root: &Path) -> Result<Value> {
        if let Some(path) = self.batch {
            let contents = std::fs::read(&path)
                .with_context(|| format!("Cannot read batch file '{}'", path.display()))?;
            let reviews: Vec<Value> = serde_json::from_slice(&contents)
                .with_context(|| format!("Cannot parse batch file '{}'", path.display()))?;
            return Ok(json!({ "reviews": reviews }));
        }

        let review_id = if let Some(path) = self.path {
            let explanation = invoke(root, "explain", json!({ "path": path }), false)?;
            explanation["review_id"]
                .as_str()
                .map(str::to_owned)
                .with_context(|| {
                    format!("No pending size review for '{path}'. Check the file first.")
                })?
        } else {
            self.review_id.context("Provide a file or a review ID")?
        };
        Ok(json!({ "review_id": review_id, "reason": self.reason }))
    }
}

fn invoke_cli(root: &Path, tool: &str, mut args: Value, json_output: bool) -> Result<Value> {
    let result = invoke(root, tool, args.clone(), false)?;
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
        args["confirmed"] = json!(true);
        return invoke(root, tool, args, false);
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

    #[test]
    fn staged_scope_is_read_only() {
        let cli = Cli::try_parse_from(["sizecheck", "check", "--staged"]).unwrap();
        let (_, args, _) = cli.command.request(Path::new(".")).unwrap();
        assert_eq!(args["scope"], "staged");
        assert_eq!(args["read_only"], true);
    }

    #[test]
    fn strict_mode_distinguishes_findings_from_incomplete_checks() {
        let findings = json!({ "status": "review_required" });
        assert_eq!(exit_status(&findings, false), 0);
        assert_eq!(exit_status(&findings, true), 1);
        assert_eq!(exit_status(&json!({ "status": "incomplete" }), true), 2);
    }
}
