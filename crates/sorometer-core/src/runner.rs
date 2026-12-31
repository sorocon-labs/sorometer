//! Runs a scenario in the Soroban host and measures every call.

use std::{
    collections::HashMap,
    fs,
    panic::{catch_unwind, AssertUnwindSafe},
    path::PathBuf,
    time::Instant,
};

use soroban_env_host::InvocationResourceLimits;
use soroban_sdk::{
    testutils::{
        cost_estimate::NetworkInvocationResourceLimits, Address as _, EnvTestConfig, Ledger,
    },
    token::StellarAssetClient,
    Address, Env, Symbol, Val, Vec as SorobanVec,
};
use sorometer_report::{Fee, Limits, Measurement, Outcome, Report, Resources};
use thiserror::Error;

use crate::{
    args::{parse_arg, ArgError},
    scenario::{Call, Expect, Scenario},
    SOROBAN_SDK_VERSION,
};

#[derive(Debug, Error)]
pub enum RunError {
    #[error("can't read WASM for contract `{contract}` at {path}: {source}")]
    Wasm {
        contract: String,
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("deploying contract `{contract}` failed: {message}")]
    Deploy { contract: String, message: String },
    #[error("minting token `{token}` failed: {message}")]
    Mint { token: String, message: String },
    #[error("{0}")]
    Arg(#[from] ArgError),
    #[error("call `{0}`: advance_seconds moves the ledger clock or sequence past its maximum")]
    ClockOverflow(String),
}

/// The per-transaction Mainnet limits that ship with soroban-sdk. `source`
/// names the exact SDK version, since limits and fee rates change between
/// versions.
pub fn mainnet_limits() -> Limits {
    let l = InvocationResourceLimits::mainnet();
    Limits {
        source: format!("Stellar Mainnet snapshot in soroban-sdk {SOROBAN_SDK_VERSION}"),
        instructions: l.instructions,
        mem_bytes: l.mem_bytes,
        disk_read_entries: l.disk_read_entries,
        write_entries: l.write_entries,
        ledger_entries: l.ledger_entries,
        disk_read_bytes: l.disk_read_bytes,
        write_bytes: l.write_bytes,
        contract_events_size_bytes: l.contract_events_size_bytes,
    }
}

fn panic_message(e: Box<dyn std::any::Any + Send>) -> String {
    e.downcast_ref::<String>()
        .cloned()
        .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_else(|| "the host panicked".into())
}

fn args(
    env: &Env,
    texts: &[String],
    names: &HashMap<String, Address>,
) -> Result<SorobanVec<Val>, RunError> {
    let mut out = SorobanVec::new(env);
    for text in texts {
        out.push_back(parse_arg(text)?.to_val(env, names)?);
    }
    Ok(out)
}

/// Deploys everything the scenario defines, then runs and measures each call
/// in order. Calls share one ledger, so later calls see earlier calls' state.
pub fn run(scenario: &Scenario) -> Result<Report, RunError> {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    env.mock_all_auths();
    // Measure calls that would exceed the network limits instead of
    // aborting them; `sorometer_report::check` reports the overrun.
    env.cost_estimate().disable_resource_limits();
    env.ledger().set_timestamp(scenario.ledger.timestamp);
    env.ledger().set_sequence_number(scenario.ledger.sequence);

    let mut names: HashMap<String, Address> = HashMap::new();
    for account in &scenario.accounts {
        names.insert(account.clone(), Address::generate(&env));
    }
    for token in &scenario.tokens {
        let sac = env.register_stellar_asset_contract_v2(names[&token.admin].clone());
        let client = StellarAssetClient::new(&env, &sac.address());
        for (holder, amount) in &token.mint {
            catch_unwind(AssertUnwindSafe(|| client.mint(&names[holder], amount))).map_err(
                |e| RunError::Mint {
                    token: token.name.clone(),
                    message: panic_message(e),
                },
            )?;
        }
        names.insert(token.name.clone(), sac.address());
    }
    for contract in &scenario.contracts {
        let path = scenario.wasm_path(contract);
        let wasm = fs::read(&path).map_err(|source| RunError::Wasm {
            contract: contract.name.clone(),
            path: path.clone(),
            source,
        })?;
        let constructor = args(&env, &contract.constructor, &names)?;
        let address = catch_unwind(AssertUnwindSafe(|| {
            env.register(wasm.as_slice(), constructor)
        }))
        .map_err(|e| RunError::Deploy {
            contract: contract.name.clone(),
            message: panic_message(e),
        })?;
        names.insert(contract.name.clone(), address);
    }

    let mut measurements = Vec::new();
    for call in &scenario.calls {
        measurements.push(measure(&env, call, &names)?);
    }
    Ok(Report {
        version: Report::VERSION,
        limits: mainnet_limits(),
        measurements,
    })
}

/// Decides whether the last run went the way the call expected. `failure` is
/// the last run's failure message, or `None` when it succeeded. With
/// `expect_error`, only a failure whose message contains that text counts.
fn outcome(call: &Call, failure: Option<String>) -> Outcome {
    match (call.expect, failure) {
        (Expect::Error, Some(message)) => match &call.expect_error {
            Some(expected) if !message.contains(expected.as_str()) => Outcome::Error {
                message: format!("expected a failure containing `{expected}`, but got: {message}"),
            },
            _ => Outcome::Ok,
        },
        (Expect::Ok, None) => Outcome::Ok,
        (Expect::Ok, Some(message)) => Outcome::Error { message },
        (Expect::Error, None) => Outcome::Error {
            message: match &call.expect_error {
                Some(expected) => {
                    format!("expected a failure containing `{expected}`, but the call succeeded")
                }
                None => "expected the call to fail, but it succeeded".into(),
            },
        },
    }
}

fn measure(
    env: &Env,
    call: &Call,
    names: &HashMap<String, Address>,
) -> Result<Measurement, RunError> {
    let contract = names[&call.contract].clone();
    let function = Symbol::new(env, &call.function);
    let call_args = args(env, &call.args, names)?;

    let mut failure = None;
    let mut elapsed_ms = 0;
    for _ in 0..call.repeat {
        if call.advance_seconds > 0 {
            let ledger = env.ledger().get();
            // Ledgers close about every five seconds.
            let ledgers = u32::try_from((call.advance_seconds / 5).max(1)).ok();
            let (Some(timestamp), Some(sequence)) = (
                ledger.timestamp.checked_add(call.advance_seconds),
                ledgers.and_then(|n| ledger.sequence_number.checked_add(n)),
            ) else {
                return Err(RunError::ClockOverflow(call.name.clone()));
            };
            env.ledger().with_mut(|l| {
                l.timestamp = timestamp;
                l.sequence_number = sequence;
            });
        }
        let started = Instant::now();
        let result = catch_unwind(AssertUnwindSafe(|| {
            env.try_invoke_contract::<Val, soroban_sdk::Error>(
                &contract,
                &function,
                call_args.clone(),
            )
        }));
        elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        failure = match result {
            Ok(Ok(_)) => None,
            Ok(Err(Ok(e))) => Some(format!("{e:?}")),
            Ok(Err(Err(e))) => Some(format!("{e:?}")),
            Err(e) => Some(panic_message(e)),
        };
    }
    let outcome = outcome(call, failure);

    let estimate = env.cost_estimate();
    let (resources, fee) =
        match catch_unwind(AssertUnwindSafe(|| (estimate.resources(), estimate.fee()))) {
            Ok(pair) => pair,
            // The host records nothing when a call fails before it starts, for
            // example on an unknown function; report zeros with the error.
            Err(_) => {
                return Ok(Measurement {
                    name: call.name.clone(),
                    contract: call.contract.clone(),
                    function: call.function.clone(),
                    outcome,
                    resources: Resources::default(),
                    fee: Fee::default(),
                    elapsed_ms,
                    inputs_hash: Some(call_inputs_hash(call)),
                })
            }
        };
    Ok(Measurement {
        name: call.name.clone(),
        contract: call.contract.clone(),
        function: call.function.clone(),
        outcome,
        resources: Resources {
            instructions: resources.instructions,
            mem_bytes: resources.mem_bytes,
            disk_read_entries: resources.disk_read_entries,
            memory_read_entries: resources.memory_read_entries,
            write_entries: resources.write_entries,
            disk_read_bytes: resources.disk_read_bytes,
            write_bytes: resources.write_bytes,
            contract_events_size_bytes: resources.contract_events_size_bytes,
            persistent_rent_ledger_bytes: resources.persistent_rent_ledger_bytes,
            temporary_rent_ledger_bytes: resources.temporary_rent_ledger_bytes,
        },
        fee: Fee {
            total: fee.total,
            instructions: fee.instructions,
            disk_read_entries: fee.disk_read_entries,
            write_entries: fee.write_entries,
            disk_read_bytes: fee.disk_read_bytes,
            write_bytes: fee.write_bytes,
            contract_events: fee.contract_events,
            persistent_entry_rent: fee.persistent_entry_rent,
            temporary_entry_rent: fee.temporary_entry_rent,
        },
        elapsed_ms,
        inputs_hash: Some(call_inputs_hash(call)),
    })
}

/// Computes a deterministic 64-bit FNV-1a hex hash of a call's inputs so
/// baseline comparisons can detect when a scenario changed its arguments or
/// configuration for the same call name.
pub(crate) fn call_inputs_hash(call: &Call) -> String {
    const FNV_OFFSET: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;
    let mut hash = FNV_OFFSET;
    let mut feed = |bytes: &[u8]| {
        for &b in &(bytes.len() as u64).to_le_bytes() {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
    };
    feed(call.contract.as_bytes());
    feed(call.function.as_bytes());
    feed(&(call.args.len() as u64).to_le_bytes());
    for arg in &call.args {
        feed(arg.as_bytes());
    }
    feed(&call.repeat.to_le_bytes());
    feed(&call.advance_seconds.to_le_bytes());
    let expect_tag = match call.expect {
        Expect::Ok => b"ok".as_slice(),
        Expect::Error => b"error".as_slice(),
    };
    feed(expect_tag);
    feed(call.expect_error.as_deref().unwrap_or("").as_bytes());
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_inputs_hash_is_stable_and_sensitive_to_inputs() {
        let base = Call {
            name: "deposit".into(),
            contract: "vault".into(),
            function: "deposit".into(),
            args: vec!["@alice".into(), "i128:100".into()],
            repeat: 1,
            advance_seconds: 0,
            expect: Expect::Ok,
            expect_error: None,
        };
        let h1 = call_inputs_hash(&base);
        let h2 = call_inputs_hash(&base);
        assert_eq!(h1, h2);
        assert_eq!(h1.len(), 16);

        let mut changed_args = base.clone();
        changed_args.args = vec!["@alice".into(), "i128:1000".into()];
        assert_ne!(h1, call_inputs_hash(&changed_args));

        let mut changed_repeat = base.clone();
        changed_repeat.repeat = 2;
        assert_ne!(h1, call_inputs_hash(&changed_repeat));

        let mut changed_advance = base.clone();
        changed_advance.advance_seconds = 60;
        assert_ne!(h1, call_inputs_hash(&changed_advance));

        let mut changed_expect = base.clone();
        changed_expect.expect = Expect::Error;
        assert_ne!(h1, call_inputs_hash(&changed_expect));
    }

    #[test]
    fn mainnet_limits_are_positive() {
        let l = mainnet_limits();
        assert!(l.instructions > 0 && l.mem_bytes > 0 && l.write_bytes > 0);
    }

    #[test]
    fn limits_name_the_sdk_version() {
        let source = mainnet_limits().source;
        let version = source
            .strip_prefix("Stellar Mainnet snapshot in soroban-sdk ")
            .unwrap_or_else(|| panic!("{source}"));
        let parts: Vec<_> = version.split(['.', '-']).collect();
        assert!(
            parts.len() >= 3 && parts[..3].iter().all(|p| p.parse::<u32>().is_ok()),
            "{source}"
        );
        // The workspace pins soroban-sdk, so the build must have found it.
        assert_eq!(version, SOROBAN_SDK_VERSION);
    }

    #[test]
    fn token_transfers_are_measured() {
        // Needs no WASM: the Stellar Asset Contract is built into the host.
        let scenario = Scenario::parse(
            r#"
accounts = ["alice", "bob"]

[[tokens]]
name = "usdc"
admin = "alice"
mint = { alice = 1_000_000 }

[[calls]]
name = "transfer"
contract = "usdc"
function = "transfer"
args = ["@alice", "@bob", "i128:250"]

[[calls]]
name = "overdraw"
contract = "usdc"
function = "transfer"
args = ["@bob", "@alice", "i128:1_000_000_000"]
expect = "error"

[[calls]]
name = "balance"
contract = "usdc"
function = "balance"
args = ["@bob"]
"#,
        )
        .unwrap();
        let report = run(&scenario).unwrap();
        assert_eq!(report.measurements.len(), 3);
        for m in &report.measurements {
            assert_eq!(m.outcome, Outcome::Ok, "{}: {:?}", m.name, m.outcome);
        }
        let transfer = report.get("transfer").unwrap();
        assert!(transfer.resources.instructions > 0);
        assert!(transfer.resources.write_entries > 0);
        assert!(transfer.fee.total > 0);
        assert!(transfer.resources.contract_events_size_bytes > 0);
    }

    #[test]
    fn mints_amounts_above_i64() {
        let scenario = Scenario::parse(
            r#"
accounts = ["alice", "bob"]

[[tokens]]
name = "usdc"
admin = "alice"
mint = { alice = "100_000_000_000_000_000_000" }

[[calls]]
name = "transfer"
contract = "usdc"
function = "transfer"
args = ["@alice", "@bob", "i128:90_000_000_000_000_000_000"]
"#,
        )
        .unwrap();
        let report = run(&scenario).unwrap();
        // The transfer is more than i64::MAX, so it only succeeds when the
        // whole amount was minted.
        assert_eq!(report.measurements[0].outcome, Outcome::Ok);
    }

    #[test]
    fn unexpected_failures_are_reported() {
        let scenario = Scenario::parse(
            r#"
accounts = ["alice", "bob"]

[[tokens]]
name = "usdc"
admin = "alice"

[[calls]]
name = "overdraw"
contract = "usdc"
function = "transfer"
args = ["@bob", "@alice", "i128:1"]
"#,
        )
        .unwrap();
        let report = run(&scenario).unwrap();
        assert!(matches!(
            report.measurements[0].outcome,
            Outcome::Error { .. }
        ));
    }

    #[test]
    fn expect_error_accepts_only_the_named_failure() {
        // The Stellar Asset Contract fails an overdraw with #10 and a negative
        // amount with #8.
        let scenario = Scenario::parse(
            r#"
accounts = ["alice", "bob"]

[[tokens]]
name = "usdc"
admin = "alice"
mint = { alice = 100 }

[[calls]]
name = "expected"
contract = "usdc"
function = "transfer"
args = ["@bob", "@alice", "i128:1_000"]
expect_error = "Error(Contract, #10)"

[[calls]]
name = "different"
contract = "usdc"
function = "transfer"
args = ["@alice", "@bob", "i128:-1"]
expect_error = "Error(Contract, #10)"

[[calls]]
name = "succeeds"
contract = "usdc"
function = "transfer"
args = ["@alice", "@bob", "i128:1"]
expect_error = "Error(Contract, #10)"
"#,
        )
        .unwrap();
        let report = run(&scenario).unwrap();
        assert_eq!(report.get("expected").unwrap().outcome, Outcome::Ok);

        let Outcome::Error { message } = &report.get("different").unwrap().outcome else {
            panic!("a different failure must not pass");
        };
        assert!(
            message.contains("expected a failure containing `Error(Contract, #10)`"),
            "{message}"
        );
        assert!(message.contains("Error(Contract, #8)"), "{message}");

        let Outcome::Error { message } = &report.get("succeeds").unwrap().outcome else {
            panic!("a success must not pass");
        };
        assert!(message.contains("but the call succeeded"), "{message}");
        assert!(message.contains("`Error(Contract, #10)`"), "{message}");
    }

    #[test]
    fn clock_overflow_is_an_error_not_a_panic() {
        let scenario = |advance: u64, repeat: u32| {
            Scenario::parse(&format!(
                r#"
accounts = ["alice"]

[[tokens]]
name = "usdc"
admin = "alice"

[[calls]]
name = "late"
contract = "usdc"
function = "decimals"
advance_seconds = {advance}
repeat = {repeat}
"#
            ))
            .unwrap()
        };
        for s in [scenario(u64::MAX, 1), scenario(u64::MAX / 2, 3)] {
            let err = run(&s).unwrap_err().to_string();
            assert!(err.contains("call `late`: advance_seconds"), "{err}");
        }
        // A large but representable step still runs.
        let ok = run(&scenario(86_400 * 365, 2)).unwrap();
        assert_eq!(ok.measurements[0].outcome, Outcome::Ok);
    }

    #[test]
    fn missing_wasm_is_a_clear_error() {
        let scenario = Scenario::parse(
            r#"
[[contracts]]
name = "ghost"
wasm = "does-not-exist.wasm"

[[calls]]
name = "boo"
contract = "ghost"
function = "boo"
"#,
        )
        .unwrap();
        let err = run(&scenario).unwrap_err().to_string();
        assert!(
            err.contains("can't read WASM for contract `ghost`"),
            "{err}"
        );
    }

    #[test]
    fn elapsed_ms_is_recorded_for_every_call() {
        let scenario = Scenario::parse(
            r#"
accounts = ["alice", "bob"]

[[tokens]]
name = "usdc"
admin = "alice"
mint = { alice = 1_000 }

[[calls]]
name = "ok_call"
contract = "usdc"
function = "transfer"
args = ["@alice", "@bob", "i128:10"]
repeat = 2

[[calls]]
name = "unknown_fn"
contract = "usdc"
function = "no_such_function"
"#,
        )
        .unwrap();
        let report = run(&scenario).unwrap();
        assert_eq!(report.measurements.len(), 2);
        let value = serde_json::to_value(&report).unwrap();
        for m in value["measurements"].as_array().unwrap() {
            assert!(m["elapsed_ms"].as_u64().is_some(), "{m}");
        }
    }
}
