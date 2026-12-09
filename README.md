# sorometer

**sorometer measures what each call to your Soroban contract costs (CPU, memory, ledger entries, bytes, events and the fee) and fails CI when a change makes a call exceed a budget, grow past a baseline or approach a Mainnet limit. It builds on the official tooling: it runs your real WASM in the same Soroban host `soroban-sdk` tests use and takes limits and fees from the snapshots that ship with it, adding the scenario file, regression checks and CI gate those tools leave to you.**

[![CI](https://github.com/sorocon-labs/sorometer/actions/workflows/ci.yml/badge.svg)](https://github.com/sorocon-labs/sorometer/actions/workflows/ci.yml)
[![Security](https://github.com/sorocon-labs/sorometer/actions/workflows/security.yml/badge.svg)](https://github.com/sorocon-labs/sorometer/actions/workflows/security.yml)
![soroban-sdk](https://img.shields.io/badge/soroban--sdk-30.0.0-blue)
![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-green)

```text
$ sorometer run -c examples/sorometer.toml --budget examples/budget.toml
Call                      CPU instructions          Memory  Entries  Write bytes  Event bytes  Fee (stroops)
counter first increment       226,286 (0%)  1,130,869 (2%)   3 (0%)     132 (0%)       0 (0%)          7,983
counter steady increment      229,581 (0%)  1,131,383 (2%)   3 (0%)     132 (0%)       0 (0%)          4,337
notes put 16 bytes            315,680 (0%)  1,209,574 (2%)   7 (1%)     220 (0%)     172 (1%)      2,211,972
notes put 4 KB                319,326 (0%)  1,214,334 (2%)   7 (1%)   4,300 (3%)     172 (1%)      2,376,608
notes get 4 KB                288,865 (0%)  1,207,547 (2%)   3 (0%)       0 (0%)       0 (0%)            203
notes get missing             283,324 (0%)  1,204,263 (2%)   3 (0%)       0 (0%)       0 (0%)            199
xlm transfer                  170,303 (0%)     28,910 (0%)   9 (2%)     520 (0%)     236 (1%)      3,332,262

Percentages are of the per-transaction limit (Stellar Mainnet snapshot in soroban-sdk 30.0.0).
```

## Why

A contract that fits the network limits today can stop fitting after an innocent refactor: a bigger storage entry, one more cross-contract call, an event with a new field. The Stellar CLI shows a transaction's resources when you simulate it on a network, and `soroban-sdk` can meter a call inside a unit test, but neither tracks costs from one commit to the next. sorometer turns those measurements into a file you can review, diff and gate on.

- **Real WASM, real host.** Contracts are deployed from their `.wasm`, so VM instantiation and storage sizes are included.
- **No network, no keys.** Everything runs locally against the host; auth is mocked.
- **Three checks.** Mainnet per-transaction limits, per-call budgets, and growth over a baseline report.
- **CI-ready.** A GitHub Action writes the report to the job summary; exit codes are 0 clean, 1 check failed, 2 run failed.

## Quick start

```bash
cargo install --locked --git https://github.com/sorocon-labs/sorometer sorometer-cli

stellar contract build                      # your contract's WASM
sorometer init                              # writes a starter sorometer.toml
sorometer run                               # table of costs
sorometer run -o base.json                  # save a baseline
sorometer run --baseline base.json          # fail if anything grew more than 5%
```

Or skip the build: each [release](https://github.com/sorocon-labs/sorometer/releases) has a prebuilt `sorometer` for Linux (x86_64, arm64), macOS (Apple silicon, Intel) and Windows (x86_64), with a `SHA256SUMS` file. See [Install](docs/install.md#download-a-release).

Try it on this repository's examples (needs the Stellar CLI):

```bash
git clone https://github.com/sorocon-labs/sorometer && cd sorometer
(cd examples && stellar contract build)
cargo run -p sorometer-cli -- run -c examples/sorometer.toml --budget examples/budget.toml
```

Full walkthrough: [docs/install.md](docs/install.md).

## A scenario

```toml
accounts = ["alice", "bob"]

[[tokens]]                       # a Stellar Asset Contract, no WASM needed
name = "usdc"
admin = "alice"
mint = { alice = 1_000_000_000 }

[[contracts]]
name = "vault"
wasm = "target/wasm32v1-none/release/vault.wasm"
constructor = ["@usdc"]

[[calls]]
name = "deposit"
contract = "vault"
function = "deposit"
args = ["@alice", "i128:5_000_000"]
repeat = 3                       # measure the third run, in steady state
```

Arguments are `type:value` strings (`u32:1`, `i128:-5`, `symbol:abc`, `string:hi`, `bytes:0xdead`, `bool:true`, `void`) or `@name` for an account, token or contract. Everything is in [docs/configuration.md](docs/configuration.md).

## In CI

```yaml
- uses: stellar/stellar-cli@v30.0.1
- run: stellar contract build
- uses: sorocon-labs/sorometer@main
  with:
    config: sorometer.toml
    budget: sorometer-budget.toml
    baseline: base/sorometer-report.json   # optional, e.g. downloaded from main
```

In a monorepo, add `working-directory: contracts` and the paths above are read from that directory. See [docs/modules/action.md](docs/modules/action.md#monorepos).

A complete two-job workflow (save a baseline on `main`, compare on pull requests) is in [docs/ci.md](docs/ci.md).

## How it works

```mermaid
flowchart LR
    S[sorometer.toml] --> P[scenario<br/>parse and validate]
    W[contract .wasm] --> R
    P --> R[runner<br/>soroban-sdk host]
    R -- "resources and fee per call" --> M[(report.json)]
    M --> C{checks}
    L[Mainnet limits<br/>from soroban-sdk] --> C
    B[budget.toml] --> C
    BL[baseline report] --> C
    C --> O[table / Markdown / JSON<br/>exit 0, 1 or 2]
```

1. The **scenario** module parses `sorometer.toml` and checks every name and argument before anything runs.
2. The **runner** creates a host with `soroban-sdk`'s test utilities, generates accounts, deploys Stellar Asset Contracts and your WASM, then invokes each call and reads the metered resources and fee estimate of the last run.
3. The **report** is a versioned JSON file, rendered as a table or Markdown.
4. **Checks** compare it with the Mainnet limits, an optional budget and an optional baseline.

## Modules

| Module | Paths | Docs |
|---|---|---|
| scenario | `crates/sorometer-core/src/scenario.rs`, `args.rs` | [docs/modules/scenario.md](docs/modules/scenario.md) |
| runner | `crates/sorometer-core/src/runner.rs` | [docs/modules/runner.md](docs/modules/runner.md) |
| report | `crates/sorometer-report/src/model.rs`, `render.rs` | [docs/modules/report.md](docs/modules/report.md) |
| budget | `crates/sorometer-report/src/budget.rs` | [docs/modules/budget.md](docs/modules/budget.md) |
| cli | `crates/sorometer-cli` | [docs/modules/cli.md](docs/modules/cli.md) |
| action | `action.yml` | [docs/modules/action.md](docs/modules/action.md) |
| devx | `.github`, `docs`, `examples` | [docs/modules/devx.md](docs/modules/devx.md) |

## Configuration

| Flag | Default | Purpose |
|---|---|---|
| `-c, --config` | `sorometer.toml` | Scenario file |
| `-o, --output` | none | Also write the JSON report here |
| `--baseline` | none | Earlier JSON report to compare with |
| `--budget` | none | TOML file of per-call caps |
| `--tolerance` | `5` | Allowed growth over the baseline, in percent |
| `--warn-at` | `80` | Warn when a call uses this share of a network limit, in percent |
| `--format` | `table` | `table`, `markdown` or `json` |
| `--human` | off | Use binary units (`KiB`, `MiB`, and so on) for byte metrics in table and Markdown output; JSON remains raw |
| `-q, --quiet` | off | Print only the findings (nothing when clean); the exit code is unchanged. Ignored with `--format json` |
| `--allow-errors` | off | Report failing calls without failing the run |

On a terminal, FAIL lines are red and warnings yellow. Piped output and `NO_COLOR=1` stay plain.

`sorometer compare base.json pr.json` runs the same checks on two saved reports and shows each call's before and after values with the change, so improvements show as well as regressions. Here a token transfer moved a larger amount and a call was added:

```text
Call                     CPU instructions                    Memory  Entries  Write bytes  Event bytes                   Fee (stroops)
transfer       155,474 -> 156,942 (+0.9%)  22,962 -> 23,122 (+0.6%)        9          520          236  3,332,251 -> 3,332,252 (+0.0%)
approve                            98,519                    17,013        6          364          256                       2,206,528
balance (new)                      47,219                     8,443        2            0            0                              34

Against the baseline: 1 changed, 1 unchanged, 1 new, 0 removed. Changes are relative to the baseline value.

warning: `balance` is new: the baseline has nothing to compare it with
```

Scenario keys, budget metrics and action inputs: [docs/configuration.md](docs/configuration.md).

## Documentation

- [Install](docs/install.md), [configuration](docs/configuration.md), [troubleshooting](docs/troubleshooting.md)
- Modules: [scenario](docs/modules/scenario.md), [runner](docs/modules/runner.md), [report](docs/modules/report.md), [budget](docs/modules/budget.md), [cli](docs/modules/cli.md), [action](docs/modules/action.md), [devx](docs/modules/devx.md)
- Design: [architecture](docs/architecture.md) and [decision records](docs/adr/README.md)

## Limitations

- Fees use the Mainnet fee snapshot in `soroban-sdk`, whose rent rate is a deliberate overestimate. Treat fees as an upper bound and compare them between runs rather than with a live network.
- Transaction size and the return value are not metered, as `soroban-sdk` documents for its cost estimates.
- Arguments cover scalar types, bytes, strings, symbols and addresses; vectors, maps and contract types are tracked in [ISSUES.md](ISSUES.md).

## Contributing

Contributions are welcome, including through [Drips Wave](https://www.drips.network/wave) (issues labelled `Stellar Wave`). Read [CONTRIBUTING.md](CONTRIBUTING.md), pick an issue from [ISSUES.md](ISSUES.md), and comment to get assigned before you start.

## License

[Apache-2.0](LICENSE)

## Installing from crates.io

Once a version tag (`v*`) is published, you can install the CLI directly from crates.io:

```sh
cargo install sorometer-cli --locked
```

Other Rust tools can also depend on the report model directly:

```toml
[dependencies]
sorometer-report = "0.1"
```

### Publishing releases

Tagging a release (`git tag vX.Y.Z && git push origin vX.Y.Z`) runs `.github/workflows/release.yml`, which builds release binaries and publishes the workspace crates to crates.io in dependency order (`sorometer-report`, `sorometer-core`, `sorometer-cli`) using the `CARGO_REGISTRY_TOKEN` repository secret.
