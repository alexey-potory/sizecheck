# CLI and MCP behavior

The CLI and MCP tools use the same [size review rules](size-review.md). The CLI starts the local MCP server with `sizecheck serve`. Each process binds to one [project root](integrations.md#codex) for its lifetime.

| Tool | Purpose |
| --- | --- |
| `check` | Report files that need review and any incomplete measurements. |
| `diff` | Compare file sizes and review policy across commits, the Git index or the working tree. |
| `budget` | Show how many code lines a file can gain before it needs review. |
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

## File budget

Run `sizecheck budget src/parser.rs --json` or call `budget` through MCP with `{"path":"src/parser.rs"}`. The command measures the working file and uses the same rules and pending rename checks as `explain`. It never writes to the cache or changes a ceiling.

The result includes the current `lines`, the rule's `threshold`, any applicable `ceiling` and the effective `limit`. A stricter rule can make the ceiling inapplicable. For example, a 350-line file with a valid ceiling of 400 and a threshold of 300 has 50 lines remaining until a writable check lowers that ceiling.

| Lines | Limit | Remaining | Excess | Status |
| ---: | ---: | ---: | ---: | --- |
| 280 | 300 | 20 | 0 | `ok` |
| 300 | 300 | 0 | 0 | `ok` |
| 320 | 300 | 0 | 20 | `review_required` |

Ignored files return `ignored` with an exclusion reason and no numeric budget. A successful query exits 0 even when review is required. A missing file or invalid input exits 2.

## Git comparisons

Run `sizecheck diff --base origin/main --target HEAD --growth --json` or call the read-only MCP tool `diff` with the following arguments.

```json
{ "base": "origin/main", "target": "HEAD", "growth": true }
```

Choose one comparison mode. Use branches, tags or commit IDs available locally.

| CLI example | MCP arguments | Compared snapshots |
| --- | --- | --- |
| `diff --base main` | `{"base":"main"}` | Common ancestor of main and HEAD → HEAD |
| `diff --base A --target B --exact` | `{"base":"A","target":"B","exact":true}` | Commit A → commit B, even for unrelated histories |
| `diff --staged` | `{"staged":true}` | HEAD → index, including staged rules and approvals |
| `diff --worktree --base A` | `{"worktree":true,"base":"A"}` | Commit A → working tree, including new files visible to Git |

Between commits, `base` is required and `target` defaults to `HEAD`. The default mode excludes changes made only on the base branch. Both local modes compare directly against `base` (default `HEAD`) and reject an explicit target or `exact` mode. Growth reporting is optional in all modes.

The report includes `mode` (`merge_base`, `exact`, `staged` or `worktree`) and the full `base` commit ID. The `target` is a full commit ID, `staged` or `worktree`. Only the default mode returns a `merge_base` ID.

Each side supplies its own regular files under the project root, including `.gitignore`, `.sizecheck/config.toml` and `.sizecheck/approvals.toml`. Missing settings use defaults and missing approvals mean no exceptions. Both sides use the running executable's counters and built-in profiles. The command skips SQLite, leaves project state untouched and never issues a `review_id`.

Commit comparisons ignore local changes. The staged comparison uses the index even if the working copy has different rules. The working tree comparison uses files on disk, including staged changes still present on disk and untracked files that Git lists with standard exclusions. Git may run configured clean filters while detecting working tree changes. Use `check --staged` to review staged files under the current working tree rules.

### Reading the report

The summary counts compared files and findings by change. A finding's `excess` is the number of code lines above the effective limit, including any applicable approval. Only changed files and files affected by policy are compared.

| Change | Meaning |
| --- | --- |
| `new` | Only the target exceeds its limit. |
| `worsened` | Both exceed their limits and the excess grew. |
| `unchanged` | The file was touched and the same positive excess remains. |
| `improved` | The excess shrank but remains positive. |
| `resolved` | Only the original file exceeded its limit. Check for deletion, exclusion or a policy change. |

Each finding has `before` and `after` measurements with code lines, threshold, applicable ceiling, limit and excess. A missing, excluded or binary file has a null measurement. The `added` and `deleted` flags refer to regular files. An exact move with unique content in both trees includes `previous_path`. Ambiguous moves and moves with edits count as deletions and additions. A target approval must appear at the destination path in the target's approvals file.

The optional `growth` list shows positive code-line deltas, largest first. Added files start at zero. Existing files need a measured starting size. Growth alone never changes the exit status.

### Reviewing policy

`policy_files` lists changed configuration, approval and Git ignore files. A change to who may approve through MCP appears in `approval_mode`. The `policy_changes` list shows per-file effects of changes to thresholds, inclusion and exceptions, even when the file content stayed the same. Changed exceptions include the old and new records, including origin and reason.

For example, suppose a file grows from 290 to 340 lines while its threshold rises from 300 to 350. Neither endpoint has a finding. The three measurements in the policy row show why.

| Field | Code lines | Limit | Excess |
| --- | ---: | ---: | ---: |
| `before` | 290 | 300 | 0 |
| `under_base_policy` | 340 | 300 | 40 |
| `after` | 340 | 350 | 0 |

Only new and worsened endpoint findings set `review_required` and cause exit 1 with CLI `--strict`. A complete comparison otherwise exits 0. Unknown revisions, a missing or ambiguous merge base in the default mode, unresolved local conflicts, invalid policy and measurement errors give `incomplete` and exit 2. File-level measurement errors include the affected path and preserve other results. For a shallow clone, fetch the base reference and enough history to establish the common ancestor before retrying.

## Approval requests

Each request includes a `review_id` and a reason. Bind the identifier to the path, file content, applicable rule, and current exception. Revalidate them before saving. If any changed, return `stale_review` and ask the caller to check again. A same-size edit invalidates a pending request even though it remains covered by an existing approval at that size.

Set the ceiling from the reviewed measurement. Callers cannot select a higher number. For a batch, require a reason per file, save valid approvals independently, and report each outcome. One stale item does not discard successful approvals for other files.

MCP rejects malformed arguments before starting an operation. Submit either a single `review_id` and `reason` or a nonempty `reviews` array of objects. Unknown fields, incorrect types and mixed request forms fail the entire request. A well-formed batch still processes each review independently.
