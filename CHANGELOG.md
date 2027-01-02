# Changelog

All notable changes are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/). The JSON report format has its own `version` field; changes to it are called out explicitly.

## [Unreleased]

### Added
- `[ledger]` now supports `min_persistent_entry_ttl`, `min_temp_entry_ttl`, and `max_entry_ttl`, defaulting to Stellar Mainnet values (`2_073_600`, `17_280`, and `3_110_400` ledgers) and applied before contracts are deployed.
- Environment variable expansion (`${VAR}`, `${VAR:-default}`, and `$${` for a literal `${`) in `contracts.wasm`, `contracts.constructor`, and `calls.args`, evaluated after TOML parsing.
- Spell check job in CI using `typos` with an allow-list in `.typos.toml` for Soroban and project terms.
- Test coverage job in CI: a table for each file in the job summary and an `lcov` artifact, without a minimum. `docs/modules/devx.md` explains how to run it locally.
- `Measurement.elapsed_ms` records wall-clock milliseconds for each measured call in JSON reports (with `#[serde(default)]` so older reports still load), and `--time` shows a `Time (ms)` column in table and Markdown output. Excluded from `METRICS`, budgets, and baseline checks. Library users get `RenderOptions`, `render_with_options`, and `render_diff_with_options`.
- `advance_seconds` accepts durations such as `"2h"` or `"1d 12h"` as well as a number of seconds.
- `sorometer compare --budget <file>` applies a budget file to two saved reports, like `run --budget`.
- Calls accept `expect_error = "..."`: the call only passes if its failure message contains that text, so a scenario can't silently measure a different failure path. It implies `expect = "error"`.
- Without `-c`, `sorometer run` looks for `sorometer.toml` in the current directory and each parent up to the repository root, and prints which file it used.
- Budget caps accept unit strings: `B`/`KB`/`KiB`/`MB`/`MiB` for byte metrics, `stroops`/`XLM` (including fractional XLM) for `fee`, and `_`-separated integer strings for all metrics.
- `sorometer run --max-headroom <pct>` warns when a measured value is below its budget cap (including `[calls."*"]` wildcard caps) by more than the configured percentage.
- `sorometer run` and `sorometer compare` accept `--deny-warnings`: any warning makes the exit code 1, and the output says the warnings were treated as failures.
- Cost history: every push to `main` appends the example report to `cost-history/history.json` on `gh-pages`, with a page charting each call's instructions and fee over commits. `docs/cost-history.md` explains how to do the same in your project.
- The GitHub Action adds an error or warning annotation for each finding, caches the compiled `sorometer` binary between runs, and can take its baseline from a branch with the `baseline-from-branch`, `baseline-artifact` and `github-token` inputs.
- CI runs the GitHub Action on macOS and Windows runners as well as on Linux, and `docs/modules/action.md` lists the supported runners.
- `sorometer run` and `sorometer compare` accept `--sort <metric>` to order table and Markdown rows largest-first (JSON keeps scenario order). Library users get `render_sorted` and `render_diff_sorted`.
- Budget files support `[calls."*"]` caps for calls without a named budget table.
- Budget files accept `*` inside call names, such as `[calls."swap_*"]`. A call uses its exact table, then the matching pattern with the most literal text, then `"*"`; two equally specific matches fail the check.
- JSON Schemas for `sorometer.toml` and budget files in `schemas/`, so editors with Taplo (such as VS Code with Even Better TOML) complete and check keys, units and durations. `docs/configuration.md` shows the `#:schema` line.
- The crates are published to crates.io on each `v*` tag, so `cargo install --locked sorometer-cli` works and other tools can depend on `sorometer-report`. Each crate has a README, categories and keywords, and CI checks that every crate packages.
- `sorometer compare` shows each call against the baseline: the before and after value of every column with the change in tenths of a percent, calls that are new or removed, and a summary line. Improvements show as well as regressions. Library users get `render_diff`.
- Release workflow: a `v*` tag builds `sorometer` for Linux (x86_64, arm64), macOS (Apple silicon, Intel) and Windows (x86_64) and attaches the archives and a `SHA256SUMS` file to the GitHub release.
- Architecture overview (`docs/architecture.md`) and decision records (`docs/adr/`) for the design choices behind the runner, the report, the checks, the action and the argument syntax.
- `examples/vault`: deposits and withdrawals of a Stellar Asset Contract token through a vault contract, so the examples measure cross-contract calls. `examples/sorometer.toml` profiles deposit, withdraw, a balance read and a refused withdrawal, and `examples/budget.toml` caps deposit and withdraw.
- `sorometer run` warns on stderr about each account, token or contract that nothing in the scenario uses. The exit code does not change. Library users get `Scenario::warnings`.

### Changed
- Default ledger TTL settings now match Stellar Mainnet instead of `soroban-sdk`'s test defaults (`4096` / `16` / `6_312_000`), so estimated fees for calls that create new persistent or temporary ledger entries are higher and reflect Mainnet rent.
- The GitHub Action downloads and SHA-256-verifies the prebuilt release binary for the runner's OS and architecture when run from a release tag (`v*`), falling back to `cargo install` when unavailable.
- Baseline checks suggest refreshing the baseline when a metric drops by more than twice the configured tolerance.
- `sorometer --version` names the soroban-sdk it was built with: `sorometer 0.1.0 (soroban-sdk 30.0.0)`.
- A baseline written by a newer sorometer, in a report format this version does not know, is refused with exit code 2 and a message saying which format it is, instead of being read with fields ignored. Library users get `Report::from_json` and `ReportError`.
- Reports name the exact soroban-sdk version in `limits.source` (for example "Stellar Mainnet snapshot in soroban-sdk 30.0.0"), read from `Cargo.lock` when sorometer is built, and checking against a baseline measured with another version warns that the numbers can change with the SDK alone. Library users get `sorometer_core::SOROBAN_SDK_VERSION`.
- Baseline checks warn about calls that are new or no longer run, so a renamed call cannot silently drop out of regression checking.

### Fixed
- A `bytes:` argument with a character that is not a hex digit is an error, instead of a crash for some characters. A sign, as in `bytes:+1`, is no longer accepted.
- Environment variable defaults nested more than 32 deep in a scenario are an error, instead of overflowing the stack.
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
