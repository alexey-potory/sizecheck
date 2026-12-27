# CLI and MCP behavior

The CLI and MCP tools use the same [size review rules](size-review.md). The CLI starts the local MCP server with `sizecheck serve`. Each process binds to one [project root](integrations.md#codex) for its lifetime.

| Tool | Purpose |
| --- | --- |
| `check` | Report files that need review and any incomplete measurements. |
| `diff` | Compare committed file sizes and review policy from a Git merge base to a target. |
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

## Git comparisons

Run `sizecheck diff --base origin/main --target HEAD --growth --json` or call the read-only MCP tool `diff` with the following arguments.

```json
{ "base": "origin/main", "target": "HEAD", "growth": true }
```

Only `base` is required. The target defaults to `HEAD` and growth reporting is off by default. Use branches, tags or commit IDs available locally. The report identifies the requested `base`, the unique `merge_base` and the `target` by full commit ID. With diverged branches, comparison starts at their common ancestor so changes made only on the base branch stay out of the report.

The command reads tracked regular files within the project root. Each revision supplies its own `.gitignore` files, `.sizecheck/config.toml` and `.sizecheck/approvals.toml`. Missing settings use defaults and missing approvals mean no exceptions. Both revisions use the running executable's counters and built-in profiles. Local edits, staged files and SQLite measurements do not affect the comparison. The command leaves the checkout and project state untouched and never issues a `review_id`.

### Reading the report

The summary counts compared files and findings by change. A finding's `excess` is the number of code lines above the effective limit, including any applicable approval. Only changed files and files affected by policy are compared.

| Change | Meaning |
| --- | --- |
| `new` | Only the target exceeds its limit. |
| `worsened` | Both exceed their limits and the excess grew. |
| `unchanged` | The file was touched and the same positive excess remains. |
| `improved` | The excess shrank but remains positive. |
| `resolved` | Only the original file exceeded its limit. Check for deletion, exclusion or a policy change. |

Each finding has `before` and `after` measurements with code lines, threshold, applicable ceiling, limit and excess. A missing, excluded or binary file has a null measurement. The `added` and `deleted` flags refer to regular files. An exact move with unique content in both trees includes `previous_path`. Ambiguous moves and moves with edits count as deletions and additions. A target approval must be committed at the destination path.

The optional `growth` list shows positive code-line deltas, largest first. Added files start at zero. Existing files need a measured starting size. Growth alone never changes the exit status.

### Reviewing policy

`policy_files` lists changed configuration, approval and Git ignore files. A change to who may approve through MCP appears in `approval_mode`. The `policy_changes` list shows per-file effects of changes to thresholds, inclusion and exceptions, even when the file content stayed the same. Changed exceptions include the old and new records, including origin and reason.

For example, suppose a file grows from 290 to 340 lines while its threshold rises from 300 to 350. Neither endpoint has a finding. The three measurements in the policy row show why.

| Field | Code lines | Limit | Excess |
| --- | ---: | ---: | ---: |
| `before` | 290 | 300 | 0 |
| `under_base_policy` | 340 | 300 | 40 |
| `after` | 340 | 350 | 0 |

Only new and worsened endpoint findings set `review_required` and cause exit 1 with CLI `--strict`. A complete comparison otherwise exits 0. Unknown revisions, missing or ambiguous merge bases, invalid committed policy and measurement errors give `incomplete` and exit 2. File-level errors include the affected path and preserve other results. For a shallow clone, fetch the base reference and enough history to establish the common ancestor before retrying.

## Approval requests

Each request includes a `review_id` and a reason. Bind the identifier to the path, file content, applicable rule, and current exception. Revalidate them before saving. If any changed, return `stale_review` and ask the caller to check again. A same-size edit invalidates a pending request even though it remains covered by an existing approval at that size.

Set the ceiling from the reviewed measurement. Callers cannot select a higher number. For a batch, require a reason per file, save valid approvals independently, and report each outcome. One stale item does not discard successful approvals for other files.

MCP rejects malformed arguments before starting an operation. Submit either a single `review_id` and `reason` or a nonempty `reviews` array of objects. Unknown fields, incorrect types and mixed request forms fail the entire request. A well-formed batch still processes each review independently.
