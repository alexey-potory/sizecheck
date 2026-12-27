# CLI and MCP behavior

The CLI and MCP tools use the same [size review rules](size-review.md). The CLI starts the local MCP server with `sizecheck serve`. Each process binds to one [project root](integrations.md#codex) for its lifetime.

| Tool | Purpose |
| --- | --- |
| `check` | Report files that need review and any incomplete measurements. |
| `explain` | Show a file's counts, applicable rule, exception, and review status. |
| `approve` | Record a reason for keeping a reviewed file at its measured size. |
| `revoke` | Withdraw an exception. |
| `list_approvals` | List exceptions, including baseline entries, filtered by origin and size. |
| `doctor` | Diagnose project and cache issues without modifying data. |

Project initialization, [profile selection and listing](profiles.md), baseline management, and [Codex setup and removal](integrations.md#codex) are CLI-only. Both interfaces use the same profile rules and expose the effective profile through `explain`. In human mode, omit both `approve` and `revoke` from MCP discovery and reject direct attempts to call them. Check the current policy before writing, including when a client obtained the tool list before a mode change.

## Checks

| Scope | Input |
| --- | --- |
| `project` | The entire project by default. |
| `paths` | Selected files and directories. |
| `changed` | Changed and new working tree files relative to Git HEAD. |
| `staged` | Prepared file contents from the Git index with current project rules and exceptions. Always read-only. |

Return a structured result with an overall status, counts, findings, and any errors. Report `ok` for a complete check without pending reviews and `review_required` for a complete check with pending reviews. If a file cannot be measured, continue with the other files, retain their findings, and return `incomplete` with errors identifying the affected paths. An incomplete result takes precedence over review status.

By default, return the first 20 findings in descending order of lines above the applicable threshold or ceiling. Include the total across all pages. Support pagination and summary-only output. Each pending review identifies the file, current size, previous measurement when known, threshold, applicable ceiling, reason, and `review_id`.

The `limit` in a finding is the line count used to calculate its excess. The top-level `changes_saved` flag reports whether the operation saved any changes to the tracked exceptions. A preview never saves changes. An incomplete check can save verified reductions, while an incomplete baseline leaves all tracked decisions unchanged.

The optional `warn_at_percent` setting under `[defaults]` enables early warnings. It is off by default. A warning alone does not require approval or fail a strict check.

| CLI result | Default exit status | With `--strict` |
| --- | --- | --- |
| Complete, no review required | 0 | 0 |
| Complete, review required | 0 | 1 |
| Incomplete or failed | 2 | 2 |

## Approval requests

Each request includes a `review_id` and a reason. Bind the identifier to the path, file content, applicable rule, and current exception. Revalidate them before saving. If any changed, return `stale_review` and ask the caller to check again. A same-size edit invalidates a pending request even though it remains covered by an existing approval at that size.

Set the ceiling from the reviewed measurement. Callers cannot select a higher number. For a batch, require a reason per file, save valid approvals independently, and report each outcome. One stale item does not discard successful approvals for other files.

MCP rejects malformed arguments before starting an operation. Submit either a single `review_id` and `reason` or a nonempty `reviews` array of objects. Unknown fields, incorrect types and mixed request forms fail the entire request. A well-formed batch still processes each review independently.
