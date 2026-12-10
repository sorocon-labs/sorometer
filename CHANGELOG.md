# Changelog

All notable changes are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/). The JSON report format has its own `version` field; changes to it are called out explicitly.

## [Unreleased]

### Added
- `advance_seconds` accepts durations such as `"2h"` or `"1d 12h"` as well as a number of seconds.
- `sorometer compare --budget <file>` applies a budget file to two saved reports, like `run --budget`.
- Without `-c`, `sorometer run` looks for `sorometer.toml` in the current directory and each parent up to the repository root, and prints which file it used.
- Budget caps accept unit strings: `B`/`KB`/`KiB`/`MB`/`MiB` for byte metrics, `stroops`/`XLM` (including fractional XLM) for `fee`, and `_`-separated integer strings for all metrics.
- `sorometer run --max-headroom <pct>` warns when a measured value is below its budget cap (including `[calls."*"]` wildcard caps) by more than the configured percentage.
- The GitHub Action adds an error or warning annotation for each finding, caches the compiled `sorometer` binary between runs, and can take its baseline from a branch with the `baseline-from-branch`, `baseline-artifact` and `github-token` inputs.
- `sorometer run` and `sorometer compare` accept `--sort <metric>` to order table and Markdown rows largest-first (JSON keeps scenario order). Library users get `render_sorted` and `render_diff_sorted`.
- Budget files support `[calls."*"]` caps for calls without a named budget table.
- `sorometer compare` shows each call against the baseline: the before and after value of every column with the change in tenths of a percent, calls that are new or removed, and a summary line. Improvements show as well as regressions. Library users get `render_diff`.
- Release workflow: a `v*` tag builds `sorometer` for Linux (x86_64, arm64), macOS (Apple silicon, Intel) and Windows (x86_64) and attaches the archives and a `SHA256SUMS` file to the GitHub release.
- Architecture overview (`docs/architecture.md`) and decision records (`docs/adr/`) for the design choices behind the runner, the report, the checks, the action and the argument syntax.

### Changed
- Baseline checks suggest refreshing the baseline when a metric drops by more than twice the configured tolerance.
- `sorometer --version` names the soroban-sdk it was built with: `sorometer 0.1.0 (soroban-sdk 30.0.0)`.
- A baseline written by a newer sorometer, in a report format this version does not know, is refused with exit code 2 and a message saying which format it is, instead of being read with fields ignored. Library users get `Report::from_json` and `ReportError`.
- Reports name the exact soroban-sdk version in `limits.source` (for example "Stellar Mainnet snapshot in soroban-sdk 30.0.0"), read from `Cargo.lock` when sorometer is built, and checking against a baseline measured with another version warns that the numbers can change with the SDK alone. Library users get `sorometer_core::SOROBAN_SDK_VERSION`.
- Baseline checks warn about calls that are new or no longer run, so a renamed call cannot silently drop out of regression checking.

### Fixed
- Unknown scenario references suggest the closest defined name when it is within two edits.
- `advance_seconds` values that would push the ledger clock or sequence past their maximum stop the run with an error naming the call, instead of panicking or wrapping around.
- `--warn-at` only accepts 1 to 100; `0` used to warn on every metric and values over 100 never warned.
- Markdown output escapes `|` in call names and error messages, so they stay in one cell.
- Failed calls no longer widen the table's columns: their cells show `-` and the errors are listed under the table.

## [0.1.0] - 2026-12-02

### Added
- `sorometer run`: deploy contracts from WASM in the Soroban host, run the calls in a scenario file and report CPU instructions, memory, ledger entries, read and write bytes, event bytes and the estimated fee for each, with each value's share of the Mainnet per-transaction limit.
- Scenario file (`sorometer.toml`): generated accounts, Stellar Asset Contracts with minted balances, contracts with constructor arguments, and calls with typed arguments, repeats, clock advances and expected failures.
- Checks: network limits (warning at 80%, failure above 100%), per-call budgets from a TOML file, and growth over a baseline report beyond a tolerance. Exit code 1 when a check fails, 2 when the run cannot complete.
- `sorometer compare` for two JSON reports and `sorometer init` for a starter scenario.
- Output as a table, Markdown or JSON.
- GitHub Action (`action.yml`) that installs sorometer, runs a scenario and writes the Markdown report to the job summary.
- Example `counter` and `notes` contracts with a scenario and budget.
