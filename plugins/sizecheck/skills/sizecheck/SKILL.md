---
name: sizecheck
description: Use the Sizecheck CLI or MCP server to check source file line budgets, review oversized files, compare size regressions in Git changes, or manage Sizecheck rules and approvals. Use for code line limits and file cohesion reviews, not disk usage or bundle sizes.
---

# Sizecheck

Use the Sizecheck MCP tools when connected to the intended project. Otherwise run the CLI from the project root with `--json` or pass `--root` with the project's absolute path. Use project-relative paths with forward slashes.

If neither MCP nor `sizecheck --version` is available, check for a user-provided executable path. If none is available, point to the [installation instructions](https://github.com/alexey-potory/sizecheck#install) and report that the check could not run. Raw line counts include comments and blanks and miss project rules.

## Choose the measurement

| Question | CLI | MCP tool and arguments |
| --- | --- | --- |
| How much can this file grow? | `sizecheck budget src/main.rs --json` | `budget {"path":"src/main.rs"}` |
| Which rule or exception applies? | `sizecheck explain src/main.rs --json` | `explain {"path":"src/main.rs"}` |
| What needs review in these files? | `sizecheck check src tests --read-only --json` | `check {"scope":"paths","paths":["src","tests"],"read_only":true}` |
| What needs review across the project? | `sizecheck check --read-only --json` | `check {"read_only":true}` |
| What grew locally since HEAD? | `sizecheck diff --worktree --growth --json` | `diff {"worktree":true,"growth":true}` |
| What regressions are staged? | `sizecheck diff --staged --strict --json` | `diff {"staged":true}` |
| What did a branch introduce? | `sizecheck diff --base origin/main --target HEAD --json` | `diff {"base":"origin/main","target":"HEAD"}` |

Replace example paths and refs with actual ones. Branch comparisons start at the merge base. For a direct comparison of two commits add `--exact`. Each side of a diff uses its own rules and approvals. Inspect `policy_changes` for relaxed limits or exclusions that hide growth.

Use `check --changed --read-only` or `check --staged` (MCP scopes `changed` or `staged` with `read_only: true`) for **all** pending reviews in changed working files or staged contents under current project rules. Use read-only checks for inspection. Staged checks and diffs are always read-only.

## Review a change

1. Before expanding an existing file, read its budget. Use the effective `limit`, including applicable exceptions. The default is 300 code lines, excluding blank and comment-only lines. Zero remaining at the limit is valid. An ignored file has no numeric budget.
2. After editing, check the affected files, including tests. Use `--no-cache` to force a recount if needed. Checks return 20 findings by default. Page with `--offset` and `--limit` when the requested scope needs more.
3. Read each flagged file. Look for independent responsibilities or test groups. Recommend a concrete split only when it improves readability. Explain when a single algorithm or workflow should stay together. Refactor only within the requested scope and recheck after edits.
4. Report scope, paths, code lines versus limits, excess and unresolved decisions. For diffs distinguish new or worsened excess from growth within limits. Include measurement errors and any saved approval changes.

Read `status` even on exit 0. For `check`, any pending review gives `review_required`. For `diff`, only new or worsened findings do. Warnings alone pass. CLI `--strict` makes these reviews exit 1. Exit 2 or `incomplete` means verification failed or is partial. Keep valid findings, identify affected inputs and use `sizecheck doctor --json` for configuration or cache issues.

## Persist decisions only when authorized

- Without configuration, checks use defaults and write nothing. In initialized projects a writable check updates the cache and can lower or retire tracked exceptions even on partial results. Inspect `changes_saved` and `.sizecheck/approvals.toml` when saving reductions.
- For an authorized agent approval, use MCP `approve` with a current working-file `review_id` from `check` or `explain` and a file-specific `reason`. Diffs supply no IDs. On `stale_review`, inspect the file and rule again before deciding. Verify the result with a read-only check.
- Respect human-only approval mode. Leave approval or revocation to the human when MCP disallows it. CLI approvals record human origin, so do not use them for agent decisions. For a human reviewer, show `sizecheck approve src/main.rs --reason "The parser implements one state machine."` with the actual path and rationale. Inspect exceptions with `sizecheck list-approvals --json` or MCP `list_approvals`.
- For requested setup, use `sizecheck init` for project rules or `sizecheck init --codex` to also register MCP in a trusted project with Sizecheck on PATH. Preview registration alone with `sizecheck setup codex --dry-run`. Only create a baseline on explicit request. It records existing oversized files as unreviewed exceptions.
