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
