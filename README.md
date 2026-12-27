# sizecheck

Sizecheck reviews source files that grow beyond a configurable line count. The CLI and local MCP server share the same project rules, approved sizes and SQLite cache.

## Windows x64 quick start

Build with `cargo portable` from the sizecheck source tree, or use an existing `sizecheck.exe`. Copy the executable to a directory on your user PATH to run the commands below from any project or register the server by name. Restart clients that were running before you changed PATH. For CLI-only use you can also invoke the executable by its full path.

Open PowerShell in a project directory.

```powershell
sizecheck check
sizecheck init
sizecheck check --strict
sizecheck explain src/parser.rs
```

A first check without initialization uses defaults and writes nothing. The default threshold is 300 lines of code. Blank lines and comment-only lines do not count. A finding asks for review. In strict mode pending reviews return exit code 1. Incomplete checks and execution errors return 2.

Run `sizecheck init --codex` to initialize and register the server for a trusted Codex project in one step. See [integration instructions](docs/integrations.md) for user-wide setup, removal, Git hooks and CI. The server communicates over stdio. Git is only needed for Git-specific operations and automatic detection of exact renames.

## Daily use

```powershell
sizecheck check --changed
sizecheck check --staged
sizecheck check src tests --read-only
sizecheck check --json --limit 20 --offset 0
sizecheck check --summary-only
sizecheck check --no-cache
sizecheck doctor
```

The staged scope counts Git index contents using the current project rules and exceptions. For a full CI run use `sizecheck check --strict --read-only --no-cache`. The fast path can miss changes that preserve both modification time and byte size. Use `--no-cache` to force a recount.

After reviewing an oversized file, split it if that improves cohesion. Otherwise record the reason for keeping it together.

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

Ignore rules win, followed by exact paths, the last matching glob, extensions, and the default. Use project-relative paths with forward slashes. Omit `warn_at_percent` to disable early warnings. Set `mode = "human"` to remove approval and revocation from MCP. This does not restrict access to the CLI.

Read the [review guide](docs/size-review.md), [storage guide](docs/storage.md), [interface reference](docs/interfaces.md), and [glossary](GLOSSARY.md) for details.

## Building the portable executable

Use Rust stable, the MSVC x64 C++ build tools and the Windows SDK on Windows. Run this command in the sizecheck source tree.

```powershell
cargo portable
```

The [Cargo alias](.cargo/config.toml) builds `target/x86_64-pc-windows-msvc/release/sizecheck.exe` with the C runtime and SQLite linked statically. It leaves the normal development profile unchanged. Once Cargo has cached the dependencies, use `cargo portable --offline` to rebuild without network access.
