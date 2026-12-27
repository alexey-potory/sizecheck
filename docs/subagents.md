# Subagents

Handle simple or tightly coupled work in the main chat. Delegate when a task has an independent deliverable, a substantial investigation, or a change that benefits from a separate review. Use only the roles needed. The coordinator owns integration, verification, and all user communication.

## Role selection

Use the named [Codex subagents](https://learn.chatgpt.com/docs/agent-configuration/subagents) below. Each linked profile defines its model, reasoning effort, and instructions. Keep this table in sync with those files.

| Profile | Use for | Model | Effort | Edits |
| --- | --- | --- | --- | --- |
| [code_scout](../.codex/agents/code_scout.toml) | Locate code, callers, and tests | `gpt-6-luna` | `low` | None |
| [rust_implementer](../.codex/agents/rust_implementer.toml) | Implement a scoped feature, fix, or refactor | `gpt-6.2-sol` | `medium` | Assigned files |
| [behavior_tester](../.codex/agents/behavior_tester.toml) | Exercise public behavior and reproduce bugs | `gpt-6.2-sol` | `medium` | Assigned tests and fixtures |
| [architect](../.codex/agents/architect.toml) | Resolve module boundaries and cross-feature design decisions | `gpt-6.3-astra` | `high` | None |
| [code_reviewer](../.codex/agents/code_reviewer.toml) | Review changes for defects, regressions, and test gaps | `gpt-6.3-astra` | `high` | None |

The [project configuration](../.codex/config.toml) allows at most three concurrent subagents in addition to the coordinator. Edit limits are instructions. Subagents inherit the coordinator's permissions.

## Coordination

1. Define the outcome, relevant context, file ownership, constraints, and checks in English. If a client only supports explicit model selection, pass the profile's model, effort, and instructions with a self-contained task.
2. Run independent tasks in parallel. Give each file one writer at a time. If tests share a source file with an implementation change, sequence the edits. Review the completed change.
3. Subagents report results, evidence, and unresolved questions to the coordinator. They never spawn other agents or commit.
4. Inspect the combined diff, resolve conflicts, and verify the integrated behavior. If a role is unavailable, handle the work locally and report the limitation.
