# Running size checks

The CLI and MCP service share the [same review rules](size-review.md). Setup leaves hooks and agent instruction files alone.

## Codex

### Install the plugin

The [Sizecheck plugin](../plugins/sizecheck/plugin.json) supplies one skill. It uses an existing Sizecheck MCP connection for the project or runs the [installed executable](../README.md#install). Installing the plugin leaves project rules and MCP settings alone.

Add the [marketplace](../.agents/plugins/marketplace.json) with `codex plugin marketplace add alexey-potory/sizecheck`. To use a local checkout instead, run `codex plugin marketplace add .` from its root and keep that directory available.

Choose how to install the plugin.

- **Desktop** — Restart the app, open **Plugins**, select **Sizecheck Plugins** as the source and install **Sizecheck**.
- **CLI** — Run `codex plugin add sizecheck@sizecheck-plugins` and verify with `codex plugin list --marketplace sizecheck-plugins`.

Start a new chat and ask `$sizecheck:sizecheck` to check a file's budget.

### Install the standalone skill

To skip the marketplace, copy the entire [sizecheck skill directory](../plugins/sizecheck/skills/sizecheck) from a checkout to one of the [Codex skill locations](https://developers.openai.com/codex/skills/).

| Scope | Destination |
| --- | --- |
| Current project | `.agents/skills/sizecheck/` under the project root |
| All your projects | `~/.agents/skills/sizecheck/` |

Keep `SKILL.md` and `agents/openai.yaml` together. Invoke the standalone skill as `$sizecheck`. Choose one installation method to avoid duplicate entries.

### Optional MCP server

Install one `sizecheck` executable on the user's PATH for both CLI and MCP. Each local MCP process serves one project over stdio. Its rules, approvals, and cache belong to [that project](storage.md). Both registration options use the same executable.

| Scope | Configuration file | Use |
| --- | --- | --- |
| User | `~/.codex/config.toml` | Make the server available across projects. |
| Project | `.codex/config.toml` in the project root | Enable or customize the server for one trusted project. |

The first release supports Codex for client configuration. The client name is an explicit CLI argument so other clients can be added later. See [Codex MCP configuration](https://developers.openai.com/codex/mcp/) for client setup and trust requirements.

| CLI command | Effect |
| --- | --- |
| `sizecheck init` | Initialize project data and leave Codex settings alone. |
| `sizecheck init --codex` | Initialize project data and register the server in the project's Codex configuration. |
| `sizecheck setup codex` | Register the server in the project configuration. |
| `sizecheck setup codex --global` | Register the server in the user configuration. |
| `sizecheck setup codex --dry-run` | Preview the project configuration change without writing anything. |
| `sizecheck unsetup codex` | Remove the project registration only. |
| `sizecheck unsetup codex --global` | Remove the user registration only. |

Setup creates missing directories and the configuration file as needed. Preserve unrelated settings, formatting, and comments. An identical entry needs no change. If an existing entry differs, show the proposed change and require confirmation before replacing it. Leave invalid TOML untouched and report the problem.

Removal affects only `[mcp_servers.sizecheck]` in the selected scope. Preserve the other scope, the executable, project rules, approvals, and cache. Removing a local entry can leave a global registration active. Ordinary checks and server startup leave Codex configuration untouched.

When the client starts the process inside the project, the following entry works for either scope.

```toml
[mcp_servers.sizecheck]
command = "sizecheck"
args = ["serve"]
```

Resolve the project root once at startup. An explicit `--root` takes precedence. Otherwise search upwards from the server's working directory for the nearest `.sizecheck/config.toml`, then fall back to the Git root and finally the working directory. When the client starts elsewhere, specify the project root explicitly, for example `sizecheck serve --root C:/Coding/MyProject`. Keep machine-specific paths out of shared configuration.

## Agent instructions

Example for a project's `AGENTS.md` when the sizecheck MCP service is configured

> Before expanding an existing file, use the sizecheck MCP budget tool to see how much room remains. After your final code changes, run the sizecheck MCP check. Review each reported file for cohesive responsibilities. Refactor where useful, then check again. Explain why any remaining oversized file should stay together. Record approval only when project policy allows it. Report unresolved reviews and incomplete checks.

## Git pre-commit

Use the staged scope to check the contents being committed. If the index contains 500 lines and the working tree has since shrunk to 290, the hook checks 500 lines.

```sh
#!/bin/sh
exec sizecheck check --staged --read-only
```

To block only new or worsened findings, use the following hook in a repository with an existing commit. It also checks the effect of staged changes to rules and approvals on unchanged files.

```sh
#!/bin/sh
exec sizecheck diff --staged --strict
```

## Continuous integration

For a pull request, make the base reference and shared history available locally. Replace `origin/main` with the pull request's base branch. This [Git comparison](interfaces.md#git-comparisons) fails on new or worsened findings and incomplete results.

```sh
sizecheck diff --base origin/main --target HEAD --strict
```

After checking out the repository and putting the executable on the runner's PATH, run the following command.

```sh
sizecheck check --read-only --no-cache
```

Review findings alone leave the default check successful. Add `--strict` to fail on pending reviews. See [check results and exit statuses](interfaces.md#checks). A read-only run cannot persist a lower ceiling. Save and commit reductions with the corresponding code changes during development.
