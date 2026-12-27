# Storage and exception lifecycle

The CLI and MCP service share one project directory. [Size review](size-review.md) defines when a file needs attention.

| Project path | Contents | Tracked in Git |
| --- | --- | --- |
| `.sizecheck/config.toml` | Project rules and approval policy | Yes |
| `.sizecheck/approvals.toml` | Reviewed approvals and explicitly marked baseline entries, including current ceilings | Yes |
| `.sizecheck/.gitignore` | The `/local/` exclusion | Yes |
| `.sizecheck/local/cache.sqlite` | Latest local measurement per file | No |
| `.sizecheck/local/write.lock` | Coordinates changes across CLI and MCP processes | No |

## Shared decisions

Keep the original reviewed size, current ceiling, threshold at review, reviewer type, time, and reason for each approval. Record baseline entries separately by origin. Keep the current ceiling in the tracked file so a fresh checkout inherits any reductions committed alongside the code.

- If an approved file falls from 500 to 450 lines, a normal check changes the tracked ceiling to 450. Commit the reduction with the source change. A read-only check reports the proposed reduction and leaves the stored ceiling at 500.
- Re-evaluate the applicable rule on each check. A stricter threshold requires a new review if the file exceeds it. Continue lowering the ceiling while the review is pending. For example, if a file approved at 500 shrinks to 400 under a stricter rule, restoring the original rule still leaves a ceiling of 400. Retire the exception when the file fits either the current threshold or the original threshold. A looser threshold alone does not require review.
- Use the original file in Git HEAD to verify a rename. Transfer an exception only if the original path is gone, exactly one new path matches its contents, the source is unambiguous, and the same rule applies. A copy gets no exception. If Git history is unavailable or identity is uncertain, evaluate the destination as a new file. The SQLite cache cannot establish a rename.
- Absence from a partial check does not establish deletion. A failed read cannot establish a smaller size.

Staged checks use the selected Git blob IDs for file contents, ignore rules and rename evidence. Working-tree checks recognize case-only renames on Windows and allow CRLF checkout text to match LF in HEAD when Git normalizes line endings. Review IDs still bind to the exact measured bytes. A pending rename is visible to `explain`, `approve` and `revoke` before a writable check moves the stored entry.

## Local measurements

SQLite stores only the latest measurement for each path. Retain enough information to check content and counting-method compatibility before reusing a count. Never store file contents. Evaluate current rules and exceptions independently of cached counts.

For a compatible counter and language, reuse the count when both file size and modification time match. If either changes, compare a content hash before recounting. An edit that preserves both metadata values can escape detection. Use `sizecheck check --no-cache` to force a recount.

After cache loss, recount files and report previous measurements as unknown. Do not infer a previous measurement from the approved ceiling. For example, after a check at 480 with a ceiling of 450, another check at 480 still requires review even though the measured change is zero.
