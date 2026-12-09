# Configuration

## Scenario file

`sorometer.toml` by default (`-c` to choose another). Unknown keys are rejected, and every name and argument is checked before anything runs.

| Key | Type | Default | Meaning |
|---|---|---|---|
| `accounts` | list of names | `[]` | Accounts to generate. Refer to them as `@name` |
| `ledger.timestamp` | integer | `1700000000` | Ledger time at the start |
| `ledger.sequence` | integer | `1000` | Ledger sequence at the start |
| `[[tokens]]` | table | | A Stellar Asset Contract. Needs no WASM |
| `tokens.name` | name | required | Refer to it as `@name`, or use it as a call's `contract` |
| `tokens.admin` | account name | required | Must be listed in `accounts` |
| `tokens.mint` | table of name to integer or string | `{}` | Balances to mint, in the token's smallest unit. Above `i64::MAX` (about 9.2e18), write the amount as a string: `{ alice = "100_000_000_000_000_000_000" }` |
| `[[contracts]]` | table | | A contract deployed from WASM |
| `contracts.name` | name | required | Refer to it as `@name` |
| `contracts.wasm` | path | required | Relative to the scenario file |
| `contracts.constructor` | list of arguments | `[]` | Constructor arguments |
| `[[calls]]` | table | at least one | A call to measure, in order |
| `calls.name` | text | required | Unique; budgets and baselines use it |
| `calls.contract` | name | required | A contract or token |
| `calls.function` | symbol | required | Function name |
| `calls.args` | list of arguments | `[]` | Arguments |
| `calls.repeat` | integer, at least 1 | `1` | Run this many times and measure the last run |
| `calls.advance_seconds` | integer | `0` | Move the clock forward before each run (and the sequence by one ledger per five seconds) |
| `calls.expect` | `"ok"` or `"error"` | `"ok"` | With `"error"`, the call must fail and its failure path is measured |
| `calls.expect_error` | text | | Implies `expect = "error"` and passes only if the failure message contains this text (for example `"Error(Contract, #3)"`). Cannot be combined with `expect = "ok"` |

Names are shared between accounts, tokens and contracts, so each must be unique. Calls run in order on one ledger: later calls see what earlier calls wrote. Authorization is mocked, so every `require_auth` passes.

### Arguments

| Form | Example |
|---|---|
| `u32:`, `i32:`, `u64:`, `i64:`, `u128:`, `i128:` | `i128:1_000_000` (underscores allowed) |
| `u256:`, `i256:` | `u256:1_000_000`, `u256:0xff` or `i256:-5` (decimal or `0x` hex, underscores allowed) |
| `bool:` | `bool:true` |
| `symbol:` | `symbol:hello` (at most 32 of a-z, A-Z, 0-9, _) |
| `string:` | `string:any text, even with: colons` |
| `bytes:` | `bytes:0xdeadbeef` (hex, `0x` optional) |
| `address:@name` or `@name` | `@alice` |
| `void` | `void` |

### Environment variables

`${VAR}` and `${VAR:-default}` are expanded after the TOML is parsed in `contracts.wasm`, `contracts.constructor`, and `calls.args` (never in keys). An unset variable without a default fails validation and names the variable. Write `$${` for a literal `${`.

For example, to point a CI job at a custom build directory without rewriting `sorometer.toml`:

```toml
[[contracts]]
name = "counter"
wasm = "${WASM_DIR:-target/wasm32v1-none/release}/counter.wasm"
constructor = ["u32:${INIT_COUNT:-0}"]

[[calls]]
name = "increment"
contract = "counter"
function = "increment"
args = ["u32:${STEP:-1}"]
```

```sh
WASM_DIR=build/wasm STEP=5 sorometer run
```

## Budget file

Per-call caps, checked with `--budget`:

```toml
[calls."*"]
instructions = 5_000_000
fee = 3_000_000

[calls."deposit"]
instructions = 7_000_000
write_bytes = 2_000
```

The wildcard caps apply to calls without their own table. A named table fully replaces the wildcard caps for that call.

Caps can be plain integers or strings with units:
- Byte metrics (`mem_bytes`, `read_bytes`, `write_bytes`, `events_bytes`): `B`, `KB`, `KiB`, `MB`, or `MiB` (for example, `write_bytes = "64 KiB"`).
- `fee`: `stroops` or `XLM` (1 XLM = 10,000,000 stroops; fractional XLM such as `fee = "0.5 XLM"` is supported).
- Any metric: string integers with `_` separators (for example, `instructions = "2_000_000"`).
- Units that do not match the metric (such as `fee = "4 KiB"`) are rejected.

| Metric | Measures |
|---|---|
| `instructions` | Modelled CPU instructions |
| `mem_bytes` | Modelled memory |
| `read_entries` | Entries read from disk (archived or classic entries) |
| `write_entries` | Entries written |
| `ledger_entries` | Footprint size: disk reads, in-memory reads and writes |
| `read_bytes` | Bytes read from disk |
| `write_bytes` | Bytes written |
| `events_bytes` | Size of contract events emitted |
| `fee` | Estimated fee in stroops |

## Output flags

| Flag | Default | Purpose |
|---|---|---|
| `--format` | `table` | `table`, `markdown` or `json` |
| `--human` | off | Use binary units (`KiB`, `MiB`, and so on) for byte metrics in table and Markdown output. JSON remains raw |
| `--sort <metric>` | scenario order | Order table and Markdown rows by a metric, largest first (for example `--sort fee`). JSON keeps scenario order |

## Checks

| Check | Fails when | Flag |
|---|---|---|
| Network limits | A metric exceeds the Mainnet per-transaction limit. A warning at `--warn-at` percent (80) | `--warn-at` |
| Budget | A metric exceeds its cap. Optional `--max-headroom <pct>` warns when a measured value is below its cap by more than `<pct>`% (including `*` wildcard caps) | `--budget`, `--max-headroom` |
| Baseline | Fails if a metric grows more than `--tolerance` percent (5); warns to refresh the baseline if it drops by more than twice that tolerance | `--baseline`, `--tolerance` |
| Errors | A call failed unexpectedly | `--allow-errors` turns this into a warning |

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Every check passed |
| 1 | At least one check failed |
| 2 | The run could not complete (bad scenario, missing WASM, unreadable file) |

## GitHub Action inputs

| Input | Default | Meaning |
|---|---|---|
| `config` | `sorometer.toml` | Scenario file |
| `baseline` | none | Baseline report; skipped if the file does not exist |
| `budget` | none | Budget file |
| `tolerance` | `5` | Allowed growth in percent |
| `output` | `sorometer-report.json` | Where the JSON report is written |
| `args` | none | Extra `sorometer run` flags |

The action builds sorometer from its own checkout, runs the scenario and appends the Markdown report to the job summary.

The composite action caches the compiled `sorometer` binary with `actions/cache@v4`, keyed on the runner OS, architecture, and action commit SHA, so subsequent runs on the same ref skip compilation.
