# Module: runner

Label: `module:runner`

Runs a validated scenario in the Soroban host and turns what the host meters into a `Report`.

| Path | What it holds |
|---|---|
| `crates/sorometer-core/src/runner.rs` | `run`, `measure`, `mainnet_limits`, `RunError` |

## How a run works

1. `Env::new_with_config` with snapshot capture off, `mock_all_auths`, and resource limit enforcement off so over-limit calls are measured instead of aborted.
2. Ledger time, sequence, and state archival TTL settings (`min_persistent_entry_ttl`, `min_temp_entry_ttl`, `max_entry_ttl`, defaulting to Stellar Mainnet values) from the scenario, applied before any contract is deployed.
3. Accounts with `Address::generate`, Stellar Asset Contracts with `register_stellar_asset_contract_v2` and `mint`, contracts with `env.register(wasm, constructor_args)`.
4. Each call runs `repeat` times with `try_invoke_contract`; the last run's `cost_estimate().resources()`, `fee()`, and wall-clock `elapsed_ms` are recorded.
5. Panics from the host are caught and reported as errors on that call or step.

## Test

```bash
cargo test -p sorometer-core runner
```

Tests use the Stellar Asset Contract, which needs no WASM, so they run without the Stellar CLI.
