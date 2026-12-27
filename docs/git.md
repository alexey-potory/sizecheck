# Git commits

Follow [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/). Keep each commit focused on one change. Write the subject and body in English.

## Subject

Use `<type>[(scope)][!]: <description>`. Brackets indicate optional parts. Use a short lowercase scope naming the affected feature or module. Start the description with an imperative verb, omit the final period, and keep the subject within 72 characters.

Use `feat` for new behavior and `fix` for bug fixes. Other types are `docs`, `test`, `refactor`, `perf`, `style`, `build`, `ci`, `chore`, and `revert`.

## Body and trailers

Leave a blank line after the subject. Explain why the change is needed and what behavior or workflow changes. Wrap prose near 72 characters. For incompatible changes, add `!` before the subject colon and include a `BREAKING CHANGE: <impact and migration>` footer.

Every commit must end with exactly one [co-author trailer](https://docs.github.com/en/pull-requests/committing-changes-to-your-project/creating-and-editing-commits/creating-a-commit-with-multiple-authors) for Codex. Separate the footer block from the body with a blank line. Preserve other co-authors and avoid duplicating the Codex trailer on amend or squash.

```text
fix(input): identify missing files in error messages

Users could not tell which input failed in a batch. Include the path
in the diagnostic so they can correct it and retry.

Co-authored-by: Codex <noreply@openai.com>
```

Verify the final message with `git log -1 --format=%B` after committing.

## Release versions

The [workflow](../.github/workflows/release.yml) checks formatting, runs
Clippy and tests on Windows x64, Linux x64 and macOS ARM64 for pull requests
targeting `master` and direct pushes to `master`. Pull requests are optional.
Each push also builds release binaries. The first successful push publishes
`v0.1.0`. Later releases use the largest applicable bump once across all
commits since the previous release. A `!` in the subject or a `BREAKING CHANGE:` footer
takes priority over the commit type. Reserve the move to `1.0.0` for an
explicit decision.

| Change | Version effect | Example |
| --- | --- | --- |
| Breaking change of any type | Minor before 1.0, major from 1.0 onward | `0.2.3` → `0.3.0` or `1.2.3` → `2.0.0` |
| `feat` | Minor | `0.2.3` → `0.3.0` |
| `fix`, `perf`, `revert` | Patch | `0.2.3` → `0.2.4` |
| `docs`, `test`, `ci`, `build`, `chore`, `style`, `refactor` | Build and test only | `0.2.3` stays unchanged |

For example, merging two fixes, a feature and a documentation change into
`v0.2.3` produces one release, `v0.3.0`. Five fixes alone produce `v0.2.4`.

Leave package versions and release tags to the workflow. It uses the
reachable `vX.Y.Z` tag matching `Cargo.toml` as its starting point. When
the version changes, the workflow builds with the updated `Cargo.toml` and
`Cargo.lock`, then pushes a `chore(release)` commit and its tag together
after all three builds pass. The CLI and MCP report `X.Y.Z`. Package
releases leave the project and cache schema versions unchanged.

### Merging a branch

Local `git merge` and `git pull` integrate changes into the current branch.
Push the updated `master` to GitHub to trigger checks and release evaluation.
Merging a pull request on GitHub updates the remote branch directly.
After a release, run `git pull --ff-only origin master` on a clean local
`master` before starting more work to pick up the version commit.

A merge commit or rebase preserves the individual changes in the history
of `master`. Check the commits since the last release with
`git log --no-merges --format=%B <last-release-tag>..HEAD`. Include commits
from merged branches when reviewing this range.

A squash puts only the final commit on `master`. Write its subject and body
to describe the full change. For example, use `feat` for a new feature with
fixes and documentation. Preserve the `!` and `BREAKING CHANGE:` footer if
any part of the resulting change breaks compatibility.

### Publication and recovery

Only the publish job needs `contents: write`. Repository rules must allow
the workflow to push to `master` and create `v*` tags. It uses the built-in
`GITHUB_TOKEN` so its own push does not start another build. If a newer
push reaches `master` during the build, the newer run covers the combined
changes.

The GitHub Release groups changes by kind and includes three executables
and `SHA256SUMS`. If uploading assets fails after the tag was pushed, use
**Re-run failed jobs** on the original Actions run. This reuses the tested
artifacts and finishes the draft. Keep the existing tag in place.
