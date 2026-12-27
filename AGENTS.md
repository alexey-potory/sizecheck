# sizecheck

## Every project chat

- Sizecheck is an unreleased prototype with no active users. Edit schemas in place and keep their version numbers unchanged, even for breaking changes. Do not add migrations or compatibility layers for earlier prototype versions.
- At the start of each chat, read and apply the installed `ponytail:ponytail`, `caveman`, and `rust-skills:rust-router` skills. Use the router to select additional Rust skills by task. If a skill is missing, report it and continue with the available guidance.
- Use English for all project code, documentation, comments, diagnostics, commits, analysis, plans, working notes, and communication between agents. Use the user's language only when communicating directly with the user.
- Ask questions at natural pauses. Text, diagrams, forms, buttons, and other interactive formats are welcome. Never use timed prompts or impose a response deadline. If a prompt might time out, ask in chat instead.
- Leave decisions that require user input open until the user replies. Continue independent work when possible. Never treat silence as consent or a default selection.
- Keep universal rules here. Put detailed rules in the relevant English guide and link it below with its scope.

## Read before working in each area

- [Architecture](docs/architecture.md) covers Rust modules, feature boundaries, folder layout, and file size reviews.
- [Storage](docs/storage.md) covers SQLite schema changes, cache invalidation, and the approval lifecycle.
- [Errors](docs/errors.md) covers returned errors, diagnostics, and recovery guidance.
- [Testing](docs/testing.md) covers expected behavior, regression tests, and verification.
- [Git](docs/git.md) covers commit subjects, descriptions, breaking changes, and mandatory Codex co-authorship.
- [Subagents](docs/subagents.md) covers when to delegate, role selection, model settings, and integration.
