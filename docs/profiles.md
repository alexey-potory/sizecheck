# Project profiles

Profiles supply size rules and ignore patterns. The executable contains all three built-ins. Copying the executable is enough. All three keep the 300-line threshold, count tests and allow any supported language.

| Name | Markers at the project root | Examples of exclusions |
| --- | --- | --- |
| [rust](../profiles/rust.toml) | `Cargo.toml` | `target/` directories and `Cargo.lock` |
| [nextjs](../profiles/nextjs.toml) | `next.config.js`, `next.config.mjs`, `next.config.ts` or a nonempty `next` dependency in `package.json` under `dependencies` or `devDependencies` | `.next/`, `node_modules/`, `next-env.d.ts`, lockfiles, root `out/` and `coverage/` |
| [unity](../profiles/unity.toml) | Both the `Assets/` directory and `ProjectSettings/ProjectVersion.txt` | Root `Library/`, `Temp/`, `Logs/`, generated solution files and all `.meta` files |

## Selection

Run `sizecheck init` once. Detection checks only the selected root, without executing project code. A malformed package manifest does not establish a Next.js dependency. With no matches, initialization keeps the ordinary defaults. Multiple matches require an explicit choice.

```powershell
sizecheck init --profile nextjs --codex
sizecheck profiles
sizecheck explain app/page.tsx
```

The top-level `profile` key in `.sizecheck/config.toml` records the choice. A later `init` keeps the existing configuration. Use `init --profile NAME` to change the root selection, or `init --profile none` to remove it. Neither option removes scoped assignments. Checks never auto-detect a profile. CLI and MCP load the saved configuration on each call, including staged checks.

## Custom profiles and multiple projects

This example applies Rust at the root and a custom Next.js profile under `web/`. Paths in a profile are relative to its assigned directory. Top-level overrides always use paths relative to the repository's sizecheck root.

```toml
version = 1
profile = "rust"

[[projects]]
path = "web"
profile = "frontend"

[profiles.frontend]
extends = "nextjs"

[profiles.frontend.defaults]
warn_at_percent = 90

[[profiles.frontend.rules]]
pattern = "app/**/*.tsx"
max_lines = 350

[files]
"web/app/layout.tsx" = 400
```

Use one assignment per directory. The deepest matching directory wins, replacing the parent profile. Assign `none` to opt a subtree out. Use forward slashes and exact directory names. Profile names are case-sensitive and may contain ASCII letters, digits, hyphens and underscores. Built-in names and `none` are reserved.

Custom profiles can stand alone or extend one built-in. They accept `[defaults]`, `[ignore]`, `[extensions]`, `[files]` and `[[rules]]` under their own name. Approval mode belongs to the whole workspace.

## Rule precedence

1. Workspace exclusions, including `.gitignore`, and the local `[ignore]` always win.
2. A local `[files]` entry can explicitly include a file excluded by a profile. Otherwise ignore patterns from both the selected profile and its base apply.
3. Check explicit size rules in the local configuration, then the selected profile, then its base. Within each, try exact file, last matching glob and extension in order.
4. For eligible source files, use the first configured `defaults.max_lines` in the same order, falling back to 300. Warning percentages inherit independently in that order. Documentation and unknown formats require an explicit rule.

`sizecheck profiles --json` lists profile definitions, active assignments and local overrides. Use `explain` for the effective result on a particular file. Its `profile` is the active selection. When a profile supplies the threshold, `rule.profile` names its provider. An ignored file reports the exclusion source and the matching pattern when available.

Changing the effective size rule invalidates pending review IDs. Existing approvals follow the usual [ceiling and threshold rules](storage.md#shared-decisions).
