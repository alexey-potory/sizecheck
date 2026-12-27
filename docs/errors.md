# Errors and diagnostics

Return human-readable English errors. A caller should understand what failed, which input or resource was involved, and why. Include a practical next step when one is known.

- Use `Result` for expected failures. Preserve the underlying cause and add context where the operation and target are known.
- Give custom errors a clear `Display` message. Keep error kinds available when callers need to choose a recovery path.
- At the executable boundary, report the failure once on stderr and return a nonzero exit status. Keep stdout available for results.
- Avoid raw debug dumps, unexplained codes, duplicated causes, and sensitive values in diagnostics.

For example, a missing input file could produce the following message.

```text
Cannot read 'report.csv' because the file was not found. Check the path and try again.
```
