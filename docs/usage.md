# Using Sizecheck

Sizecheck reviews source files that grow beyond a configurable line count. The CLI and local MCP server share the same project rules, approved sizes and SQLite cache.

## First check

[Install Sizecheck](../README.md#install) and open a terminal in your project directory. For CLI-only use you can also invoke the executable by its full path. Replace the sample paths below with files in your project.

```powershell
sizecheck check
sizecheck init
sizecheck check --strict
sizecheck explain src/parser.rs
```

A first check without initialization uses defaults and writes nothing. The default threshold is 300 lines of code. Blank lines and comment-only lines do not count. A finding asks for review. In strict mode pending reviews return exit code 1. Incomplete checks and execution errors return 2.

Run `sizecheck init --codex` to initialize and register the server for a trusted Codex project in one step. See [integration instructions](integrations.md) for user-wide setup, removal, Git hooks and CI. The server communicates over stdio. Git is only needed for Git-specific operations and automatic detection of exact renames.

## Project profiles

The first `sizecheck init` detects Rust, Next.js or Unity at the project root and saves the selection in `.sizecheck/config.toml`. Each built-in profile keeps the 300-line threshold and excludes common generated output. An unrecognized project uses the ordinary defaults. If several profiles match, select one explicitly.

```powershell
sizecheck profiles
sizecheck init --profile rust
sizecheck explain src/main.rs
```

Use `--profile nextjs` or `--profile unity` for those projects. Use `--profile none` to disable the root profile. Running `init` again only changes the selected profile when you pass `--profile`. The selection also applies to MCP. See [profiles](profiles.md) for custom rules, overrides and multiple projects in one repository.

## Daily use

```powershell
sizecheck check --changed
sizecheck check --staged
sizecheck check src tests --read-only
sizecheck check --json --limit 20 --offset 0
sizecheck check --summary-only
sizecheck check --no-cache
sizecheck budget src/parser.rs
sizecheck doctor
```

The staged scope counts Git index contents using the current project rules and exceptions. For a full CI run use `sizecheck check --strict --read-only --no-cache`.

Before editing a file, run `sizecheck budget src/parser.rs` to see how many code lines you can add before it needs review. A file with 280 lines and a limit of 300 has 20 lines remaining. The command respects existing approvals and leaves the cache and approvals untouched.

After a commit, checkout or reset, run `sizecheck check` to check the whole working tree. Each file last measured at a different Git HEAD gets a content hash check before its count can be reused. With the same HEAD or without Git, the fast path can miss edits that preserve both modification time and byte size. Use `--no-cache` to force a recount.

## Comparing changes

To review a branch, replace `origin/master` with its base reference. To review just the last commit, use `HEAD~1`.

```powershell
sizecheck diff --base origin/master
sizecheck diff --base HEAD~1 --target HEAD --growth --json
sizecheck diff --base origin/master --target HEAD --exact
sizecheck diff --staged --strict
sizecheck diff --worktree --growth
```

The [Git comparison](interfaces.md#git-comparisons) starts at the merge base by default. Use `--exact` to compare two commits directly. Compare the next commit with `HEAD` using `--staged`, or include unstaged edits and new files using `--worktree`. Both local modes accept a different `--base`. Each side supplies its own code, rules and approvals.

Use `--strict` to fail on new or worsened findings. Use `--growth` to see which files grew even if they stayed under their limits. The MCP tools are also called `budget` and `diff`.

## Reviewing a file

After reviewing an oversized file, split it if that improves cohesion. Otherwise record the reason for keeping it together. Use `revoke` if you later decide to withdraw the approval.

```powershell
sizecheck approve src/parser.rs --reason "The parser implements one state machine."
sizecheck list-approvals --origin human
sizecheck revoke src/parser.rs
```

For a specific prior measurement, use `sizecheck approve --review-id <ID> --reason <TEXT>` with the ID from the check. Batch input for `sizecheck approve --batch reviews.json` is an array of objects with `review_id` and `reason`.

A normal check lowers the ceiling on a shrinking approved file and removes an exception when the file returns to its threshold. Commit changes to `.sizecheck/approvals.toml` with the source. A preview with `--read-only` leaves the ceiling and cache untouched.

For an existing project, `sizecheck baseline` explicitly records current oversized files as unreviewed exceptions. Replacing the baseline requires `sizecheck baseline --replace` and interactive confirmation.

## Configuration

Edit `.sizecheck/config.toml`. This example illustrates each level of the rule hierarchy.

```toml
version = 1

[defaults]
max_lines = 300
warn_at_percent = 90

[approval]
mode = "agent"

[ignore]
patterns = ["vendor/**", "**/*.generated.cs"]

[extensions]
cs = 350

[[rules]]
pattern = "tests/**"
max_lines = 500

[files]
"src/constants.rs" = 800
```

Within one policy, ignore rules win, followed by exact paths, the last matching glob, extensions, and the default. Use project-relative paths with forward slashes. See [rule precedence](profiles.md#rule-precedence) for profile overrides. Warnings are off unless the project or profile sets `warn_at_percent`. Set `mode = "human"` to remove approval and revocation from MCP. This does not restrict access to the CLI.

Read the [review guide](size-review.md), [storage guide](storage.md), [interface reference](interfaces.md), and [glossary](../GLOSSARY.md) for details.

## Building from source

Use stable Rust and a C compiler for bundled SQLite. On Linux and macOS, run `cargo build --release --locked` in the Sizecheck source tree. The executable is `target/release/sizecheck`.

On Windows x64, install the MSVC x64 C++ build tools and the Windows SDK, then run the following command.

```powershell
cargo portable
```

The [Cargo alias](../.cargo/config.toml) builds `target/x86_64-pc-windows-msvc/release/sizecheck.exe` with the C runtime and SQLite linked statically. It leaves the normal development profile unchanged. Once Cargo has cached the dependencies, use `cargo portable --offline` to rebuild without network access.
