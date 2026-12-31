# Module: budget

Label: `module:budget`

Checks a report against network limits, a budget file and a baseline report.

| Path | What it holds |
|---|---|
| `crates/sorometer-report/src/budget.rs` | `Budget`, `CallBudget`, `CheckOptions`, `check`, `Finding`, `FindingKind` |

## Rules

- A check produces `Finding`s; only `Failure` findings change the exit code, unless the CLI runs with `--deny-warnings`.
- Improvements never fail. Growth is compared per metric, in integer percent.
- Unknown metric names in a budget file are an error, not ignored.
- Each measurement records a deterministic `inputs_hash` of its call inputs (`contract`, `function`, `args`, `repeat`, `advance_seconds`, `expect`); when a baseline and current measurement have different `inputs_hash` values, a warning is emitted and the call's change is not counted as a regression. Older reports without `inputs_hash` compare as usual.

## Test

```bash
cargo test -p sorometer-report budget
```
