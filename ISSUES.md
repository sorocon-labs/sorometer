# Issues

Eighty-three scoped issues across the seven sorometer modules, tagged **trivial**, **medium** or **high** by implementation effort, not by importance.

Every issue names the files and functions involved, says what to change, and lists acceptance criteria a reviewer can check, including tests. They come from the code as it is: where an issue says a field is an `i64` or a check skips a case, that is a real line in this repository.

**All of them are filed on GitHub and the numbers match.** #5 here is [issue #5 on GitHub](https://github.com/sorocon-labs/sorometer/issues/5). This file is the readable index; discussion and assignment happen on GitHub. Labels there mirror this file: `module:*`, `trivial` / `medium` / `high`, `bug` / `enhancement`, and `Stellar Wave`.

The biggest gaps are **#12** (arguments need a type prefix because the contract spec is not read) and **#21** (profiling against real ledger state). The quickest wins for new contributors are listed under Where to start.

| Module | Issues | trivial | medium | high |
|---|---|---|---|---|
| `module:scenario`: scenario file and arguments | 13 | 9 | 3 | 1 |
| `module:runner`: Soroban host runner | 12 | 5 | 5 | 2 |
| `module:report`: report model and output | 12 | 9 | 3 | 0 |
| `module:budget`: limit, budget and baseline checks | 12 | 7 | 5 | 0 |
| `module:cli`: the sorometer command | 10 | 7 | 3 | 0 |
| `module:action`: the GitHub Action | 12 | 7 | 5 | 0 |
| `module:devx`: CI, docs, examples | 12 | 6 | 5 | 1 |
| **Total** | **83** | **50** | **29** | **4** |

## Where to start

These touch one or two files and have an obvious finished state (`good first issue`): [#5](https://github.com/sorocon-labs/sorometer/issues/5), [#6](https://github.com/sorocon-labs/sorometer/issues/6), [#14](https://github.com/sorocon-labs/sorometer/issues/14), [#24](https://github.com/sorocon-labs/sorometer/issues/24), [#25](https://github.com/sorocon-labs/sorometer/issues/25), [#32](https://github.com/sorocon-labs/sorometer/issues/32), [#33](https://github.com/sorocon-labs/sorometer/issues/33), [#40](https://github.com/sorocon-labs/sorometer/issues/40), [#41](https://github.com/sorocon-labs/sorometer/issues/41), [#50](https://github.com/sorocon-labs/sorometer/issues/50), [#55](https://github.com/sorocon-labs/sorometer/issues/55), [#56](https://github.com/sorocon-labs/sorometer/issues/56), [#97](https://github.com/sorocon-labs/sorometer/issues/97), [#101](https://github.com/sorocon-labs/sorometer/issues/101), [#105](https://github.com/sorocon-labs/sorometer/issues/105), [#107](https://github.com/sorocon-labs/sorometer/issues/107), [#108](https://github.com/sorocon-labs/sorometer/issues/108), [#151](https://github.com/sorocon-labs/sorometer/issues/151), [#154](https://github.com/sorocon-labs/sorometer/issues/154), [#155](https://github.com/sorocon-labs/sorometer/issues/155), [#159](https://github.com/sorocon-labs/sorometer/issues/159).

Comment on an issue to ask for it, then wait until a maintainer assigns it to you before you start. Pull requests for an issue that is not assigned to their author are closed without review. Issues marked **Overlaps** touch the same code as another issue: agree on who does what on the issue first.

---

## `module:scenario`: scenario file and arguments

Paths: `crates/sorometer-core/src/scenario.rs`, `args.rs`

### trivial

- **[#5](https://github.com/sorocon-labs/sorometer/issues/5) Mint amounts above i64 cannot be written** (bug, good first issue)
  `TokenSpec.mint` in `crates/sorometer-core/src/scenario.rs` is a `BTreeMap<String, i64>`, but token balances are `i128`.
- **[#6](https://github.com/sorocon-labs/sorometer/issues/6) Suggest the closest name for unknown references** (enhancement, good first issue)
  `ScenarioError::UnknownName` says ``refers to `alcie`, which is not defined``.
- **[#7](https://github.com/sorocon-labs/sorometer/issues/7) `u256` and `i256` arguments** (enhancement)
  `parse_arg` in `crates/sorometer-core/src/args.rs` supports integers up to 128 bits.
- **[#8](https://github.com/sorocon-labs/sorometer/issues/8) `bytesn:` arguments for fixed-length bytes** (enhancement)
  `bytes:` always produces `Bytes`.
- **[#9](https://github.com/sorocon-labs/sorometer/issues/9) `advance_ledgers` for calls that depend on the sequence** (enhancement)
  `Call.advance_seconds` moves the sequence by one ledger per five seconds (`runner.rs`).
- **[#13](https://github.com/sorocon-labs/sorometer/issues/13) Validate the ledger section** (enhancement)
  `LedgerSpec` accepts a `sequence` of 0 and any `timestamp`, including values the runner then overflows when `advance_seconds` is added.
  Overlaps: #14.
- **[#96](https://github.com/sorocon-labs/sorometer/issues/96) Expect a specific error, not any error** (enhancement)
  `expect = "error"` accepts any failure: in `measure` in `crates/sorometer-core/src/runner.rs`, `(Expect::Error, Some(_))` becomes `Outcome::Ok`.
- **[#97](https://github.com/sorocon-labs/sorometer/issues/97) Durations such as `2h` for `advance_seconds`** (enhancement, good first issue)
  `Call.advance_seconds` in `crates/sorometer-core/src/scenario.rs` takes a number of seconds, so moving the clock by 30 days for a vesting or TTL test is written `advance_seconds = 2592000`, which is hard to read and easy to get wrong.
- **[#151](https://github.com/sorocon-labs/sorometer/issues/151) Warn about accounts, tokens and contracts that no call uses** (enhancement, good first issue)
  `Scenario::validate` in `crates/sorometer-core/src/scenario.rs` rejects names that are referenced but not defined, but not the other way round.

### medium

- **[#10](https://github.com/sorocon-labs/sorometer/issues/10) Vector and map arguments** (enhancement)
  `Arg` has no vector or map variants, so any function taking `Vec<T>` or `Map<K, V>` cannot be called from a scenario.
- **[#11](https://github.com/sorocon-labs/sorometer/issues/11) Share setup between scenarios with `include`** (enhancement)
  Projects with several scenario files repeat the same accounts, tokens and contracts in each one.
- **[#98](https://github.com/sorocon-labs/sorometer/issues/98) Environment variables in scenario files** (enhancement)
  Paths and arguments in `sorometer.toml` are fixed.

### high

- **[#12](https://github.com/sorocon-labs/sorometer/issues/12) Type arguments from the contract spec** (enhancement)
  Every argument needs a `type:` prefix because sorometer does not read the contract's interface.
  Overlaps: #18.

---

## `module:runner`: Soroban host runner

Paths: `crates/sorometer-core/src/runner.rs`

### trivial

- **[#14](https://github.com/sorocon-labs/sorometer/issues/14) `advance_seconds` overflows the ledger clock** (bug, good first issue)
  `measure` in `crates/sorometer-core/src/runner.rs` does `l.timestamp += call.advance_seconds` and `l.sequence_number += (call.advance_seconds / 5).max(1) as u32`.
  Overlaps: #13.
- **[#15](https://github.com/sorocon-labs/sorometer/issues/15) Record which soroban-sdk version produced a report** (enhancement)
  `mainnet_limits` sets `Limits.source` to "Stellar Mainnet snapshot in soroban-sdk" without the version, so two reports from different SDK versions look comparable when their limits and fee rates differ.
- **[#16](https://github.com/sorocon-labs/sorometer/issues/16) Keep the call's return value in the report** (enhancement)
  `measure` discards the successful return value.
- **[#23](https://github.com/sorocon-labs/sorometer/issues/23) Name the step that failed during setup** (enhancement)
  `RunError::Mint` and `RunError::Deploy` carry the host's panic message, which for a constructor failure is a long host error dump.
- **[#100](https://github.com/sorocon-labs/sorometer/issues/100) Record how long each call took** (enhancement)
  Reports only hold modelled resources.

### medium

- **[#17](https://github.com/sorocon-labs/sorometer/issues/17) Measure the first and the last run of repeated calls** (enhancement)
  With `repeat = 3` only the last run is recorded, but the first run (creating storage entries) is often the expensive one users need to budget for.
  Overlaps: #29.
- **[#18](https://github.com/sorocon-labs/sorometer/issues/18) Explain `Error(Context, InvalidAction)` with the contract's interface** (enhancement)
  A wrong function name or argument type produces `Error(Context, InvalidAction)` from the host with no detail (see `docs/troubleshooting.md`).
  Overlaps: #12.
- **[#19](https://github.com/sorocon-labs/sorometer/issues/19) Strict authorization per call** (enhancement)
  `run` calls `env.mock_all_auths()`, so a call that would fail authorization on a network still measures as a success, and the cost of real signature checks is not included.
- **[#20](https://github.com/sorocon-labs/sorometer/issues/20) Measure contract upload and deployment** (enhancement)
  `run` registers each contract with `env.register(wasm, args)` but does not measure it.
- **[#99](https://github.com/sorocon-labs/sorometer/issues/99) Network TTL settings for new ledger entries** (enhancement)
  `run` in `crates/sorometer-core/src/runner.rs` sets only the ledger `timestamp` and `sequence`, so every call runs with soroban-sdk's test defaults: `min_persistent_entry_ttl` 4096, `min_temp_entry_ttl` 16 and `max_entry_ttl` 6,312,000 ledgers (`testutils.rs` in soroban-sdk 30).

### high

- **[#21](https://github.com/sorocon-labs/sorometer/issues/21) Run against a ledger snapshot** (enhancement)
  Scenarios start from an empty ledger.
- **[#22](https://github.com/sorocon-labs/sorometer/issues/22) Profile calls that restore archived entries** (enhancement)
  Live entries are read from memory and cost nothing in disk reads, so scenarios never show the expensive path where a call touches archived state.

---

## `module:report`: report model and output

Paths: `crates/sorometer-report/src/model.rs`, `render.rs`

### trivial

- **[#24](https://github.com/sorocon-labs/sorometer/issues/24) Failed calls break the table's column widths** (bug, good first issue)
  In `render.rs`, a failed call puts `error: <message>` in the first metric column.
- **[#25](https://github.com/sorocon-labs/sorometer/issues/25) CSV output** (enhancement, good first issue)
  `Format` offers table, Markdown and JSON.
- **[#26](https://github.com/sorocon-labs/sorometer/issues/26) Choose table columns** (enhancement)
  `COLUMNS` in `render.rs` is fixed at instructions, memory, entries, write bytes, event bytes and fee.
- **[#27](https://github.com/sorocon-labs/sorometer/issues/27) Show the fee breakdown** (enhancement)
  `Fee` records instructions, reads, writes, events and rent separately, but output only shows `total`.
- **[#28](https://github.com/sorocon-labs/sorometer/issues/28) Record the sorometer version in reports** (enhancement)
  `Report` has a format `version` but not the sorometer version that wrote it, which matters when comparing reports across upgrades.
  Overlaps: #34.
- **[#31](https://github.com/sorocon-labs/sorometer/issues/31) Human units for memory and bytes** (enhancement)
  `thousands` prints `1,214,596` for memory.
- **[#64](https://github.com/sorocon-labs/sorometer/issues/64) Markdown output breaks on a `|` in a call name** (bug)
  `markdown` in `crates/sorometer-report/src/render.rs` joins cells with ` | ` and only replaces newlines.
- **[#101](https://github.com/sorocon-labs/sorometer/issues/101) Sort the table with `--sort`** (enhancement, good first issue)
  The table lists calls in scenario order.
- **[#102](https://github.com/sorocon-labs/sorometer/issues/102) Totals across all calls** (enhancement)
  When a scenario models one user flow (approve, deposit, withdraw), what matters is the flow's total fee, but the table only shows each call.

### medium

- **[#29](https://github.com/sorocon-labs/sorometer/issues/29) Diff table for `sorometer compare`** (enhancement)
  `compare` renders the current report plus findings.
  Overlaps: #33.
- **[#30](https://github.com/sorocon-labs/sorometer/issues/30) JUnit XML output** (enhancement)
  CI systems (GitLab, Jenkins, Azure) show test failures from JUnit XML.
- **[#152](https://github.com/sorocon-labs/sorometer/issues/152) Warn when a baseline call ran with different inputs** (enhancement)
  Baseline checks in `crates/sorometer-report/src/budget.rs` match calls by name only.

---

## `module:budget`: limit, budget and baseline checks

Paths: `crates/sorometer-report/src/budget.rs`

### trivial

- **[#32](https://github.com/sorocon-labs/sorometer/issues/32) Validate `--warn-at` and `--tolerance`** (enhancement, good first issue)
  `CheckOptions.warn_at_pct` accepts any `u32`.
- **[#33](https://github.com/sorocon-labs/sorometer/issues/33) Report calls added or removed since the baseline** (enhancement, good first issue)
  In `check`, a call missing from the baseline is skipped (`let Some(before) = baseline.get(...) else { continue }`) and calls that disappeared are never mentioned.
- **[#34](https://github.com/sorocon-labs/sorometer/issues/34) Refuse baselines written in a newer report format** (enhancement)
  `read_report` in the CLI deserializes any JSON that fits the structs.
- **[#35](https://github.com/sorocon-labs/sorometer/issues/35) Default budget for every call** (enhancement)
  `Budget.calls` needs one table per call name.
- **[#39](https://github.com/sorocon-labs/sorometer/issues/39) Hint to refresh the baseline after big improvements** (enhancement)
  Improvements never fail, so a baseline can become much looser than the code it guards and later regressions up to that level pass.
- **[#103](https://github.com/sorocon-labs/sorometer/issues/103) Units in budget caps** (enhancement)
  `CallBudget` in `crates/sorometer-report/src/budget.rs` is a map of `i64`, so caps are raw numbers such as `write_bytes = 65536` and `fee = 5000000`, which reviewers have to convert in their heads.
- **[#154](https://github.com/sorocon-labs/sorometer/issues/154) `--deny-warnings` to fail on warnings** (enhancement, good first issue)
  Warnings (near a network limit, calls added or removed, a stale baseline) never change the exit code, as `docs/adr/004-findings-and-exit-codes.md` describes.

### medium

- **[#36](https://github.com/sorocon-labs/sorometer/issues/36) Budgets as a share of the network limit** (enhancement)
  Budget caps are absolute numbers.
- **[#37](https://github.com/sorocon-labs/sorometer/issues/37) Tolerance per metric** (enhancement)
  `--tolerance` applies the same percentage to every metric.
- **[#38](https://github.com/sorocon-labs/sorometer/issues/38) Choose the network limits** (enhancement)
  Checks always use `InvocationResourceLimits::mainnet()`.
- **[#104](https://github.com/sorocon-labs/sorometer/issues/104) Flag budgets with too much headroom** (enhancement)
  A cap far above what a call uses protects nothing: `fee = 50_000_000` on a call that costs 300,000 lets it grow more than 150 times before anything fails.
- **[#153](https://github.com/sorocon-labs/sorometer/issues/153) Patterns in budget call names** (enhancement)
  `Budget.calls` in `crates/sorometer-report/src/budget.rs` takes exact call names plus a single `"*"` wildcard.

---

## `module:cli`: the sorometer command

Paths: `crates/sorometer-cli`

### trivial

- **[#40](https://github.com/sorocon-labs/sorometer/issues/40) `--quiet` to print only findings** (enhancement, good first issue)
  `sorometer run` always prints the full table.
- **[#41](https://github.com/sorocon-labs/sorometer/issues/41) Shell completions** (enhancement, good first issue)
  There is no way to get tab completion for commands and flags.
- **[#42](https://github.com/sorocon-labs/sorometer/issues/42) Show the soroban-sdk version in `--version`** (enhancement)
  `sorometer --version` prints only sorometer's version, but the measurements depend on the Soroban host version it was built with.
  Overlaps: #15.
- **[#43](https://github.com/sorocon-labs/sorometer/issues/43) Colour FAIL and warning lines** (enhancement)
  Findings print as plain text.
- **[#46](https://github.com/sorocon-labs/sorometer/issues/46) Run a subset of calls with `--only`** (enhancement)
  Calls share ledger state, so all of them must run, but users looking at one call want only its row.
- **[#105](https://github.com/sorocon-labs/sorometer/issues/105) `--budget` for `sorometer compare`** (enhancement, good first issue)
  `sorometer compare` (`Command::Compare` in `crates/sorometer-cli/src/main.rs`) only checks against the baseline.
- **[#107](https://github.com/sorocon-labs/sorometer/issues/107) Find `sorometer.toml` in parent directories** (enhancement, good first issue)
  `run -c` defaults to `sorometer.toml` in the current directory, so running `sorometer run` from a contract's subdirectory fails with a missing-file error.

### medium

- **[#44](https://github.com/sorocon-labs/sorometer/issues/44) Write a budget from a report** (enhancement)
  Writing `budget.toml` by hand means copying numbers out of a run.
- **[#45](https://github.com/sorocon-labs/sorometer/issues/45) `sorometer init --wasm` from a contract's interface** (enhancement)
  `init` writes a generic starter that profiles a token transfer.
  Overlaps: #12.
- **[#106](https://github.com/sorocon-labs/sorometer/issues/106) `sorometer check` to validate files without running** (enhancement)
  Mistakes in a scenario or budget file only show up when `sorometer run` reaches them, after the WASM is built and contracts are deployed.

---

## `module:action`: the GitHub Action

Paths: `action.yml`

### trivial

- **[#49](https://github.com/sorocon-labs/sorometer/issues/49) Outputs for the result** (enhancement)
  The action exposes only `report`.
- **[#50](https://github.com/sorocon-labs/sorometer/issues/50) `working-directory` input** (enhancement, good first issue)
  All paths are relative to the repository root.
- **[#52](https://github.com/sorocon-labs/sorometer/issues/52) Test that the action fails on a broken budget** (enhancement)
  CI runs the action only on a passing scenario, so a change that stops it failing would go unnoticed.
- **[#53](https://github.com/sorocon-labs/sorometer/issues/53) Full workflow example in the docs** (enhancement)
  `docs/modules/action.md` and the README show a few lines of YAML.
- **[#108](https://github.com/sorocon-labs/sorometer/issues/108) Upload the report as an artifact** (enhancement, good first issue)
  The action writes the JSON report to `inputs.output` but leaves it on the runner (`action.yml`).
- **[#109](https://github.com/sorocon-labs/sorometer/issues/109) Annotations for findings** (enhancement)
  Findings only appear in the job summary and the log (`action.yml` tees the Markdown output into `$GITHUB_STEP_SUMMARY`).
- **[#155](https://github.com/sorocon-labs/sorometer/issues/155) Test the annotation code the action runs, not a copy** (enhancement, good first issue)
  The "Action annotation formatting and escaping" step in `.github/workflows/ci.yml` pastes the annotation loop from `action.yml` and tests the copy.

### medium

- **[#47](https://github.com/sorocon-labs/sorometer/issues/47) Cache the sorometer build** (enhancement)
  The action runs `cargo install --path` on every run, compiling the Soroban host each time (several minutes).
- **[#48](https://github.com/sorocon-labs/sorometer/issues/48) Comment the report on pull requests** (enhancement)
  The report goes to the job summary, which reviewers rarely open.
- **[#51](https://github.com/sorocon-labs/sorometer/issues/51) Use the report from main as the baseline** (enhancement)
  Comparing against main means each workflow has to download main's artifact itself.
- **[#54](https://github.com/sorocon-labs/sorometer/issues/54) Download a prebuilt binary instead of compiling** (enhancement)
  Even with caching, the first run compiles sorometer.
  Overlaps: #61.
- **[#156](https://github.com/sorocon-labs/sorometer/issues/156) Run the action on macOS and Windows** (enhancement)
  The `examples` job in `.github/workflows/ci.yml` runs the action only on `ubuntu-latest`.

---

## `module:devx`: CI, docs, examples

Paths: `.github`, `docs`, `examples`

### trivial

- **[#55](https://github.com/sorocon-labs/sorometer/issues/55) Dev container** (enhancement, good first issue)
  Profiling the examples needs Rust, the `wasm32v1-none` target and the Stellar CLI version CI uses.
- **[#56](https://github.com/sorocon-labs/sorometer/issues/56) Spell check with `typos`** (enhancement, good first issue)
  Docs and messages have no spell check.
- **[#57](https://github.com/sorocon-labs/sorometer/issues/57) Link checker for the docs** (enhancement)
  `docs/` and the README link to each other and to source files; renames break links silently.
- **[#58](https://github.com/sorocon-labs/sorometer/issues/58) Declare and test the minimum Rust version** (enhancement)
  `Cargo.toml` has no `rust-version`, so users on older toolchains get confusing errors from the Soroban host crates.
- **[#59](https://github.com/sorocon-labs/sorometer/issues/59) Windows CI job** (enhancement)
  sorometer resolves WASM paths relative to the scenario file, and contributors on Windows run it, but CI only runs on Linux.
- **[#159](https://github.com/sorocon-labs/sorometer/issues/159) Test coverage report in CI** (enhancement, good first issue)
  Nothing shows which parts of the crates the tests reach.

### medium

- **[#60](https://github.com/sorocon-labs/sorometer/issues/60) Example with cross-contract calls** (enhancement)
  `counter` and `notes` make no cross-contract calls, which are where costs grow fastest (each call instantiates another VM).
- **[#61](https://github.com/sorocon-labs/sorometer/issues/61) Release binaries for Linux, macOS and Windows** (enhancement)
  Installing means compiling from git.
- **[#62](https://github.com/sorocon-labs/sorometer/issues/62) Publish the crates to crates.io** (enhancement)
  `cargo install sorometer-cli` does not work because nothing is published, and other tools cannot depend on `sorometer-report`.
  Overlaps: #61.
- **[#157](https://github.com/sorocon-labs/sorometer/issues/157) JSON Schema for `sorometer.toml` and budget files** (enhancement)
  Editors cannot complete or check keys in `sorometer.toml` or budget files.
- **[#158](https://github.com/sorocon-labs/sorometer/issues/158) Fuzz the parsers** (testing)
  Scenario and budget files come from users and pull requests.

### high

- **[#63](https://github.com/sorocon-labs/sorometer/issues/63) Cost history for main on GitHub Pages** (enhancement)
  Each run's report is an artifact that expires.
