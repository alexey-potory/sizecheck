# Rust architecture

Use a lightweight form of Feature-Sliced Design. Organize code around user capabilities. Within a feature, separate modules by responsibility. Add a layer or directory only when it has code to own.

## Layout

| Location | Responsibility |
| --- | --- |
| `src/main.rs` | Start the program, report the final error, and set the exit status. |
| `src/app.rs` or `src/app/` | Wire dependencies and coordinate workflows that span features. |
| `src/features/<feature>.rs` | Own one capability and expose its small public API. |
| `src/features/<feature>/` | Hold private submodules when a feature grows. Declare them from `<feature>.rs`. |
| `src/shared/` | Hold stable, feature-independent code with multiple real consumers. |
| `tests/` | Exercise public behavior across the crate or executable boundary. |

Use Rust module roots such as `src/features.rs` and `src/shared.rs` as needed. A small program can start in `main.rs`. Keep feature-specific types, validation, errors, and tests close to the feature.

## Dependencies

The application calls feature APIs. Features may depend on shared modules. Shared modules never depend on features or the application. Coordinate peer features in the application layer. Keep internals private and expose the narrowest visibility needed by callers.

## Size checks

- `shared::config` compiles the local policy and [project profiles](profiles.md) with the same rule matcher. The built-in TOML files are embedded at compile time. Root detection runs only in the initialization workflow.
- `features::files` selects paths. Its selection supplies a `shared::workspace::Source` for the working tree or the pinned Git index. Committed Git trees implement the same interface. Use the same source for content and exact path checks. Only working tree files have metadata for the SQLite cache.
- `features::size::plan` detects the language once and asks the configuration for a matching rule. Explicit rules can include documentation and unknown formats. Language detection stays independent of threshold selection.
- `features::size::Measurements` reads eligible files through the source and owns counting and caching. Its inspection exposes counts for reporting and a smaller `SizeEvidence` value for review.
- `features::approvals` evaluates the evidence and the current exception. It owns warnings, review IDs and ceiling changes. The application resolves renames, coordinates persistence and aggregates the resulting outcomes for CLI and MCP.
- `app::diff` compares commits, the Git index and the working tree with their respective policies. It reuses uncached measurements and the approval limit calculation. Evaluating the target under both policies separates the effect of code changes from [policy changes](interfaces.md#reviewing-policy).

## File size review

Review any source file with **more than 300 lines of code**, including tests, when working on it. Exclude blank and comment-only lines. This threshold triggers a review, never an automatic failure.

Look for separate responsibilities, independent reasons to change, or a coherent group of tests. Split along those boundaries when it improves readability and preserves the public API. Keep a cohesive file intact when splitting would scatter one algorithm or obscure a single workflow. Briefly explain that decision in the review or handoff. Avoid arbitrary numbered fragments.
