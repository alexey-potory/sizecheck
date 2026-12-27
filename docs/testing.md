# Behavior tests

Start with the expected outcome for a given input or action. Name each test after that behavior. A refactor that preserves the contract should leave the test valid.

- Cover the normal outcome, meaningful boundaries, and expected failures. For a bug fix, reproduce the failure with a regression test and verify the fix.
- Use focused module tests for local rules and integration tests for public workflows. For executable behavior, check relevant output, exit status, and observable side effects.
- Assert results and documented guarantees. Avoid assertions about private helpers, call order, storage layout, or mock counts unless the contract requires them.
- For errors, check the relevant kind and useful context. Match full wording only when the exact text is part of the contract. Avoid depending on localized OS messages.

For example, a missing input should produce a failed exit status and identify the input on stderr. The test should remain valid if the file reader changes.

## Verification

Run focused tests during development. Before handing off Rust changes, run the applicable checks and report anything skipped or failing.

```sh
cargo fmt --check
cargo clippy --all-targets
cargo test
```

For documentation and configuration changes, check links, examples, and configuration loading.
