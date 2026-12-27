# Size review

The CLI and MCP service use the same [review terms](../GLOSSARY.md) and rules. Without a project configuration, checks use defaults in read-only mode. Run `sizecheck init` to enable persistent approvals and caching.

## Checking files

Check the whole project by default and reuse cached counts for unchanged files. Also support explicit paths, changes relative to Git HEAD, and staged content. See [check scopes and results](interfaces.md#checks).

Respect `.gitignore` and skip `.git/`, `.sizecheck/`, binary files, and documentation by default. Do not follow symbolic links. Include supported source languages and their tests. Projects can opt into additional formats. For a selected format without a language counter, count nonblank lines, including any comments.

For a project without profiles, resolve each eligible path in this order. Stop at the first match. [Profile precedence](profiles.md#rule-precedence) describes how project settings override inherited rules.

1. An ignore rule excludes the path.
2. An exact file rule sets the threshold.
3. The last matching glob rule sets the threshold.
4. An extension rule sets the threshold.
5. The project default applies.

The default review threshold is 300 lines of code. Count test code, imports, attributes, standalone braces, and code with trailing comments. Skip blank and whitespace-only lines, comment-only lines including documentation comments, and lines containing only parts of a block comment.

Code after a closing block comment counts on the same line. Whitespace-only lines stay blank inside multiline literals, including lines containing only Unicode spaces. The counter uses lexical rules for C, C++, C#, Go, Java, JavaScript, TypeScript, JSX, TSX and Rust. It recognizes common literal forms but does not parse the full language grammar. For example, unusual JavaScript contexts can make regular expressions hard to distinguish from division. Other supported formats use Tokei, with notebook counts based on cell contents.

For example, with a default of 300, an `rs` threshold of 350, glob rules `src/**` at 400 and then `src/tests/**` at 600, and an exact rule for `src/tests/parser.rs` at 800, the parser gets 800. Its sibling `src/tests/storage.rs` gets 600. An ignored path stays excluded even if an exact rule matches.

## Reviewing growth

A file above its threshold needs review on every check unless a current size exception covers it. A finding invites a decision about [file cohesion](architecture.md#file-size-review) and does not by itself fail the check.

Every approval requires a reason. [Share approvals through Git](adr/0002-share-approvals-through-git.md) and [lower ceilings as files shrink](adr/0001-lower-approved-ceilings-as-files-shrink.md).

The `[approval]` section of `.sizecheck/config.toml` supports two modes from the first release.

| `mode` | MCP approval | CLI approval |
| --- | --- | --- |
| `"agent"` (default) | Allowed after review | Allowed |
| `"human"` | Unavailable, including direct calls | Allowed |

This setting controls the MCP interface. Anyone with terminal access, including an agent, can still invoke the CLI.

For an existing project, run `sizecheck init` to set up the project. A separate, explicit `sizecheck baseline` records existing oversized files at their current sizes. Mark those entries as baseline exceptions so reviewers can distinguish them from reviewed approvals. Subsequent growth follows the same rules for both. Baseline creation is CLI-only. Replacing a baseline requires a separate CLI operation with explicit user confirmation.

By default, `sizecheck check` saves lower ceilings and removes exceptions for files back within their threshold. It never grants a new exception or raises a ceiling. Use `sizecheck check --read-only` to preview the result without writing changes. See [storage and exception lifecycle](storage.md) for rule changes, renames, and cache behavior.

For a file with a threshold of 300, each row starts where the previous row ended. These checks use the default write mode.

| Action | Result | Approved ceiling |
| --- | --- | --- |
| Check at 300 | Within threshold | None |
| Check at 500 | Review required | None |
| Check again at 500 | Review still required | None |
| Approve at 500 with a reason | Approved | 500 |
| Edit and check at 500 | Covered | 500 |
| Check at 450 | Covered | 450 |
| Check at 480 | Review required | 450 |
| Check at 300 | Within threshold | None |
| Check at 301 | Review required | None |

## Diagnostics and integrations

`sizecheck doctor` reports invalid configuration, malformed records, exceptions for missing or ignored files, unmatched rules, and local cache issues. It leaves project data unchanged.

See [integration examples](integrations.md) for running checks after agent edits, before a commit, and in CI.
