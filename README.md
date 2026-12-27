# Sizecheck

[![Build and test](https://github.com/alexey-potory/sizecheck/actions/workflows/release.yml/badge.svg?branch=master)](https://github.com/alexey-potory/sizecheck/actions/workflows/release.yml)
[![Latest release](https://img.shields.io/github/v/release/alexey-potory/sizecheck)](https://github.com/alexey-potory/sizecheck/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**Keep source files small, focused, and reviewable.** Sizecheck gives developers and AI coding agents a shared way to review file growth through a CLI and a local MCP server.

```console
$ sizecheck budget src/parser.rs
'src/parser.rs' has 280 code lines and can gain 20 before exceeding its limit of 300.
```

By default, Sizecheck flags files over 300 lines of code, excluding blanks and comment-only lines. If a 320-line parser belongs together, approve it with a reason. When it shrinks to 310 lines, the next check lowers its approved ceiling to 310. Growth beyond that prompts a fresh review.

## Install

Download one executable from the [latest release](https://github.com/alexey-potory/sizecheck/releases/latest).

| Platform | Download |
| --- | --- |
| Windows x64 | [sizecheck-windows-x64.exe](https://github.com/alexey-potory/sizecheck/releases/latest/download/sizecheck-windows-x64.exe) |
| Linux x64 | [sizecheck-linux-x64](https://github.com/alexey-potory/sizecheck/releases/latest/download/sizecheck-linux-x64) |
| macOS Apple silicon | [sizecheck-macos-arm64](https://github.com/alexey-potory/sizecheck/releases/latest/download/sizecheck-macos-arm64) |

Rename the file to `sizecheck.exe` on Windows or `sizecheck` on Linux and macOS. On Linux and macOS, run `chmod +x sizecheck`. Place it in a directory on your `PATH`, restart any open clients and run `sizecheck --version`.

[SHA-256 checksums](https://github.com/alexey-potory/sizecheck/releases/latest/download/SHA256SUMS) · [Build from source](docs/usage.md#building-from-source)

## Quick start

From your project root, run `sizecheck check`. In a project without Sizecheck configuration, this first check writes nothing.

Run `sizecheck init` to save project rules and enable approvals and caching. It detects [Rust, Next.js and Unity](docs/profiles.md) projects and excludes common generated files.

Try these commands with a path from your project.

```sh
sizecheck budget src/parser.rs
sizecheck explain src/parser.rs
sizecheck diff --staged --strict
```

The last command checks the staged changes against `HEAD`. It exits with code 1 for new or worsened findings and 2 for an incomplete or failed comparison.

After reviewing an oversized file, split it if that makes the code easier to follow. To keep it together, record your decision and commit the updated `.sizecheck/approvals.toml` alongside the code.

```sh
sizecheck approve src/parser.rs --reason "The parser implements one state machine."
```

Adopting Sizecheck in an existing codebase? Run `sizecheck baseline` after initialization to track future growth while keeping existing oversized files marked as unreviewed.

## Use with Codex

Run `sizecheck init --codex` in a trusted project to initialize Sizecheck and register its local MCP server. The CLI and MCP tools use the same rules and approvals. Try asking Codex the following.

> Check the file budget before editing the parser. After the change, review any new size findings and explain whether the file should be split.

[Usage and configuration](docs/usage.md) · [Codex, Git hooks and CI](docs/integrations.md) · [CLI and MCP reference](docs/interfaces.md) · [Review rules](docs/size-review.md) · [MIT license](LICENSE)
