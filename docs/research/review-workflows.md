# What should reviewers look at next?

Start with a read-only pull request report shared by the CLI and MCP. Today, [changed and staged checks](../interfaces.md#checks) inspect local edits. A clean checkout can still contain an entire branch of committed changes. The [local cache](../storage.md#local-measurements) holds only the latest measurement per path, so it cannot reliably answer what changed on that branch.

The [CodeScene MCP server](https://codescene.com/product/code-health-mcp) already offers local change analysis and pre-commit feedback. [Desloppify](https://github.com/peteromallet/desloppify) maintains a prioritized queue across sessions. A useful focus for sizecheck is explaining exactly why a change passed, what the project agreed to tolerate and whether that agreement still holds. Keep one portable executable and make the report useful without a hosted service or an LLM.

## What the current executable showed

I measured Rust files from both Git trees with the same portable build at `4b5e3b2`, using `git show <revision>:<path>` and `sizecheck explain` in an unconfigured temporary directory. The maximum was 292 lines of code in both trees. The [default check](../size-review.md) found no oversized files. But `git diff --shortstat 5d2eef4 4b5e3b2 -- '*.rs'` reported 32 changed files, 2,859 insertions and 1,009 deletions. Git counts physical edits. The table counts code.

| Path | `5d2eef4` | `4b5e3b2` | Change |
| --- | ---: | ---: | ---: |
| `src/app/review.rs` | 151 | 239 | +88 |
| `src/features/files/git.rs` | 233 | 133 | −100 |
| `tests/git.rs` | 89 | 248 | +159 |
| `src/shared/config.rs` | 292 | 292 | 0 |

This is one refactoring commit. Growth alone says little about quality, especially in tests. Show separate production and test lists on request. Leave stable files out of the default summary.

Two isolated experiments used `check --strict --read-only --no-cache --json` on synthetic Rust files.

| Experiment | Observed result | Opportunity |
| --- | --- | --- |
| Keep 340 code lines. Change the limit from 300 to 350, then try ignoring the path instead. | Exit codes 1, 0 and 0. The last run checked zero files. | Distinguish fixing code, changing a limit and excluding a file. |
| Approve 500 lines. Preview at 450, then preview at 480. | Both runs exited 0 and proposed reductions from 500. Neither saved a change. | Offer a CI check for reductions that should have been committed. |

These results follow the [documented preview behavior](../storage.md#shared-decisions). The following features are proposals.

## 1. Show what the branch introduced

[SonarQube](https://docs.sonarsource.com/sonarqube-server/user-guide/about-new-code) focuses pull request analysis on new code. [Semgrep](https://docs.semgrep.dev/deployment/add-semgrep-to-ci) compares findings before and after a reference revision.

Compare committed files at the [Git merge base and branch tip](https://git-scm.com/docs/git-diff). Group findings by whether they are new, worse, unchanged, improved or resolved. With a 300-line threshold and no exception, a file that shrinks from 420 to 390 still needs review under [current rules](../size-review.md#reviewing-growth). Mark it as improved so reviewers can distinguish it from a new violation. If the merge base is unavailable, report an incomplete comparison.

## 2. Explain changes to review policy

[ESLint](https://eslint.org/docs/latest/use/suppressions) tracks suppressed violations by file and rule and can prune unused allowances. Sizecheck already [lowers approved ceilings](../storage.md#shared-decisions) and records reasons.

Show which findings disappeared because someone raised a threshold, added an ignore pattern or granted an exception. Evaluate affected paths even when only configuration changed. Keep legitimate policy changes visible without automatically blocking them.

Use three evaluations to separate the causes.

1. Evaluate the original code with the original policy.
2. Evaluate the proposed code with the original policy to isolate the effect of code changes.
3. Evaluate the proposed code with the proposed policy to explain the final result.

For example, a file can grow from 290 to 340 lines in the same commit that raises the threshold to 350. Both endpoints pass. The middle evaluation reveals a 40-line excess under the previous policy. Identify approvals separately from threshold changes. Include newly ignored paths, deleted files, and changes to who can approve through MCP. Treat missing Git history and unreadable policy as incomplete.

An independent small release could add an opt-in CI flag such as `check --read-only --require-synced-approvals`. Use the existing [proposed changes](../interfaces.md#checks) to flag an outstanding reduction, retirement or verified rename. Show the command to run locally and the file to commit. Keep existing strict mode unchanged. This catches the 450-line reduction at the time of review. It cannot reconstruct an earlier unrecorded minimum later.

## 3. Prioritize unreviewed exceptions

[CodeScene](https://codescene.com/use-cases/refactoring-targets) combines development activity with code health to rank refactoring candidates.

Offer a short list of [baseline entries](../size-review.md#reviewing-growth) ordered by recent Git activity. Show the time window, commit count and current excess so an agent can explain its choice. A mass reformat can inflate activity. Keep ranking advisory and identify limited history.

## 4. Check the boundaries of an agent task

[Agent Worktree Guard](https://github.com/manuelsampedro1/agent-worktree-guard) takes a snapshot of dirty paths before an agent session. [Danger](https://danger.systems/js/) demonstrates project-specific review rules based on changed files.

Offer a local checkpoint before an edit and a report afterwards. Remember the Git revision, paths, file hashes and measurements without storing source. Compare against that checkpoint even if the working tree already had edits. Report pre-existing edits touched again, changes outside an explicit path list and missing companion files. Concurrent edits make authorship uncertain. A checkpoint shows what changed during the interval, never who changed it.

Use the full change list before filtering by source type, including deletions and both sides of renames. A change to `src/app/mcp/schema.rs` could prompt a review of `docs/interfaces.md` and MCP tests. A documentation reminder is advisory. A Unity project can use a stronger rule to check whether an asset moved with its [matching metadata and identifier](https://docs.unity.com/en-us/engine/6000.0/manual/assets-and-media/import-assets/asset-metadata). Neither rule requires counting documentation or metadata as source.

## 5. Point to changed lines missing tests

[diff-cover](https://github.com/Bachmann1234/diff_cover) matches coverage reports against Git diffs. The report and checkout must agree on source paths.

Accept an existing coverage report and return uncovered line ranges beside changed files, including small ones. Start with one format. Show unmatched files as unknown and warn when the report cannot be tied to the reviewed revision. Keep test execution outside sizecheck.

## 6. Catch new dependency violations

[Import Linter](https://import-linter.readthedocs.io/en/stable/contract_types/) supports forbidden dependencies and guidance on how to fix violations.

Pilot one [project rule](../architecture.md#dependencies) using resolved dependency data from a language-specific tool. Flag a new import from shared code into a feature, point to the source location and explain the allowed direction. An existing file-size approval should never excuse a new dependency. Defer enforcement until the analyzer can distinguish missing data from a clean result.

## 7. Show which function grew inside an approved file

The [ceiling decision](../adr/0001-lower-approved-ceilings-as-files-shrink.md) deliberately permits same-size rewrites. A 500-line file might keep its approval while one method grows from 40 to 160 lines. Offer the changed method, line range and growth as review context. Pilot one language using a grammar such as [Tree-sitter with Rust bindings](https://docs.rs/tree-sitter/latest/tree_sitter/). Check overloaded methods, moves, parse failures and executable size before adding further grammars. Avoid automatic approvals for ambiguous matches.

## Suggested pilot

Start with a read-only `sizecheck diff --base master --target HEAD` and an equivalent MCP call. Resolve the merge base and tip once, print the commit IDs, and compare the committed trees independently of the working directory and SQLite. Return new and worsened findings, policy effects, improvements and a separate optional growth list. Keep the existing `check` and approval format intact. A historical result must never authorize a working-tree approval.

Replay the two synthetic cases above plus a true fix, a pure rename, a rule-only commit and a missing merge base. Verify the same report after a cache reset and with unrelated local edits. Then try the report on real changes and ask reviewers which entries led to a decision. Drop noisy defaults before introducing any new blocking rules.
