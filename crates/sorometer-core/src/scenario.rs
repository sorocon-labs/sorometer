//! The scenario file, `sorometer.toml` by default.

use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Deserializer};
use thiserror::Error;

use crate::args::{is_symbol, parse_arg, Arg, ArgError};

// === Types

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    #[serde(default)]
    pub ledger: LedgerSpec,
    /// Accounts to generate, referred to as `@name` in arguments.
    #[serde(default)]
    pub accounts: Vec<String>,
    /// Stellar Asset Contracts to deploy, referred to as `@name`.
    #[serde(default)]
    pub tokens: Vec<TokenSpec>,
    #[serde(default)]
    pub contracts: Vec<ContractSpec>,
    pub calls: Vec<Call>,
    /// Directory the scenario was loaded from; WASM paths are relative to it.
    #[serde(skip)]
    pub root: PathBuf,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerSpec {
    #[serde(default = "LedgerSpec::default_timestamp")]
    pub timestamp: u64,
    #[serde(default = "LedgerSpec::default_sequence")]
    pub sequence: u32,
}

impl LedgerSpec {
    fn default_timestamp() -> u64 {
        1_700_000_000
    }
    fn default_sequence() -> u32 {
        1_000
    }
}

impl Default for LedgerSpec {
    fn default() -> Self {
        LedgerSpec {
            timestamp: Self::default_timestamp(),
            sequence: Self::default_sequence(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenSpec {
    pub name: String,
    /// Account that administers the token; must be listed in `accounts`.
    pub admin: String,
    /// Balances to mint, by account name, in the token's smallest unit.
    /// Each is a TOML integer or, for amounts above `i64::MAX`, a string
    /// such as `"100_000_000_000_000_000_000"`.
    #[serde(default, deserialize_with = "mint_amounts")]
    pub mint: BTreeMap<String, i128>,
}

/// A mint amount as written: TOML integers stop at `i64::MAX`, so larger
/// balances are written as strings.
#[derive(Deserialize)]
#[serde(untagged)]
enum Amount {
    Int(i64),
    Text(String),
}

fn mint_amounts<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, i128>, D::Error> {
    BTreeMap::<String, Amount>::deserialize(d)?
        .into_iter()
        .map(|(holder, amount)| {
            let value = match amount {
                Amount::Int(n) => i128::from(n),
                Amount::Text(t) => t.replace('_', "").parse().map_err(|_| {
                    serde::de::Error::custom(format!(
                        "mint amount for `{holder}`: `{t}` is not a valid i128"
                    ))
                })?,
            };
            Ok((holder, value))
        })
        .collect()
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractSpec {
    pub name: String,
    /// Path to the contract WASM, relative to the scenario file.
    pub wasm: PathBuf,
    /// Constructor arguments, in the same `type:value` form as call arguments.
    #[serde(default)]
    pub constructor: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Expect {
    #[default]
    Ok,
    /// The call is expected to fail; its failure path is what gets measured.
    Error,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    /// Unique name; budgets and baselines refer to the call by it.
    pub name: String,
    pub contract: String,
    pub function: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Run the call this many times and measure the last run, so storage is
    /// in its steady state.
    #[serde(default = "Call::default_repeat")]
    pub repeat: u32,
    /// Seconds to move the ledger clock forward before each run.
    #[serde(default)]
    pub advance_seconds: u64,
    #[serde(default)]
    pub expect: Expect,
}

impl Call {
    fn default_repeat() -> u32 {
        1
    }
}

#[derive(Debug, Error)]
pub enum ScenarioError {
    #[error("can't read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path}: {source}")]
    Parse {
        path: PathBuf,
        source: Box<toml::de::Error>,
    },
    #[error("the name `{0}` is used twice; accounts, tokens, contracts and calls each need unique names")]
    DuplicateName(String),
    #[error(
        "{context} refers to `{name}`, which is not defined in the scenario{suggestion}",
        suggestion = suggestion
            .as_ref()
            .map(|name| format!("; did you mean `{name}`?"))
            .unwrap_or_default()
    )]
    UnknownName {
        context: String,
        name: String,
        suggestion: Option<String>,
    },
    #[error("{context}: {source}")]
    Arg { context: String, source: ArgError },
    #[error("call `{call}`: `{function}` is not a valid function name")]
    InvalidFunction { call: String, function: String },
    #[error("call `{0}`: repeat must be at least 1")]
    ZeroRepeat(String),
    #[error("{context}: environment variable `{name}` is not set")]
    UnsetEnvVar { context: String, name: String },
    #[error("{context}: invalid environment variable syntax `{raw}` ({reason})")]
    InvalidEnvVar {
        context: String,
        raw: String,
        reason: String,
    },
    #[error("the scenario has no calls")]
    NoCalls,
}

// === Loading

impl Scenario {
    pub fn load(path: &Path) -> Result<Scenario, ScenarioError> {
        let text = fs::read_to_string(path).map_err(|source| ScenarioError::Read {
            path: path.into(),
            source,
        })?;
        let mut scenario = Scenario::parse(&text).map_err(|e| match e {
            ScenarioError::Parse { source, .. } => ScenarioError::Parse {
                path: path.into(),
                source,
            },
            other => other,
        })?;
        scenario.root = path.parent().map(Path::to_path_buf).unwrap_or_default();
        Ok(scenario)
    }

    /// Parses and validates a scenario, expanding `${VAR}` and `${VAR:-default}`
    /// from the process environment in contract WASM paths, constructor
    /// arguments, and call arguments. WASM paths are resolved later, against
    /// `root`.
    pub fn parse(text: &str) -> Result<Scenario, ScenarioError> {
        Self::parse_with_env(text, |name| std::env::var(name).ok())
    }

    /// Parses and validates a scenario using a custom environment lookup.
    pub fn parse_with_env<F>(text: &str, lookup: F) -> Result<Scenario, ScenarioError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let mut scenario: Scenario =
            toml::from_str(text).map_err(|source| ScenarioError::Parse {
                path: PathBuf::new(),
                source: Box::new(source),
            })?;
        scenario.expand_env(&lookup)?;
        scenario.validate()?;
        Ok(scenario)
    }

    fn expand_env<F>(&mut self, lookup: &F) -> Result<(), ScenarioError>
    where
        F: Fn(&str) -> Option<String>,
    {
        for contract in &mut self.contracts {
            if let Some(raw) = contract.wasm.to_str() {
                let expanded =
                    expand_env_str(raw, &format!("contract `{}` wasm", contract.name), lookup)?;
                contract.wasm = PathBuf::from(expanded);
            }
            let ctx = format!("contract `{}` constructor", contract.name);
            for arg in &mut contract.constructor {
                *arg = expand_env_str(arg, &ctx, lookup)?;
            }
        }
        for call in &mut self.calls {
            let ctx = format!("call `{}`", call.name);
            for arg in &mut call.args {
                *arg = expand_env_str(arg, &ctx, lookup)?;
            }
        }
        Ok(())
    }

    pub fn wasm_path(&self, contract: &ContractSpec) -> PathBuf {
        self.root.join(&contract.wasm)
    }

    fn validate(&self) -> Result<(), ScenarioError> {
        if self.calls.is_empty() {
            return Err(ScenarioError::NoCalls);
        }
        let names: Vec<&str> = self
            .accounts
            .iter()
            .map(String::as_str)
            .chain(self.tokens.iter().map(|t| t.name.as_str()))
            .chain(self.contracts.iter().map(|c| c.name.as_str()))
            .collect();
        let mut addresses = HashSet::new();
        for &name in &names {
            if !addresses.insert(name) {
                return Err(ScenarioError::DuplicateName(name.into()));
            }
        }
        let accounts: HashSet<_> = self.accounts.iter().map(String::as_str).collect();
        let unknown = |context: String, name: &str| ScenarioError::UnknownName {
            context,
            name: name.into(),
            suggestion: closest_name(name, &names),
        };
        for token in &self.tokens {
            if !accounts.contains(token.admin.as_str()) {
                return Err(unknown(
                    format!("token `{}` admin", token.name),
                    &token.admin,
                ));
            }
            for holder in token.mint.keys() {
                if !addresses.contains(holder.as_str()) {
                    return Err(unknown(format!("token `{}` mint", token.name), holder));
                }
            }
        }
        let check_args = |context: String, args: &[String]| -> Result<(), ScenarioError> {
            for text in args {
                let arg: Arg = parse_arg(text).map_err(|source| ScenarioError::Arg {
                    context: context.clone(),
                    source,
                })?;
                if let Some(name) = arg.name() {
                    if !addresses.contains(name) {
                        return Err(unknown(context.clone(), name));
                    }
                }
            }
            Ok(())
        };
        for contract in &self.contracts {
            check_args(
                format!("contract `{}` constructor", contract.name),
                &contract.constructor,
            )?;
        }
        let contracts: HashSet<_> = self
            .contracts
            .iter()
            .map(|c| c.name.as_str())
            .chain(self.tokens.iter().map(|t| t.name.as_str()))
            .collect();
        let mut calls = HashSet::new();
        for call in &self.calls {
            if !calls.insert(call.name.as_str()) {
                return Err(ScenarioError::DuplicateName(call.name.clone()));
            }
            if !contracts.contains(call.contract.as_str()) {
                return Err(unknown(format!("call `{}`", call.name), &call.contract));
            }
            if !is_symbol(&call.function) || call.function.is_empty() {
                return Err(ScenarioError::InvalidFunction {
                    call: call.name.clone(),
                    function: call.function.clone(),
                });
            }
            if call.repeat == 0 {
                return Err(ScenarioError::ZeroRepeat(call.name.clone()));
            }
            check_args(format!("call `{}`", call.name), &call.args)?;
        }
        Ok(())
    }
}

fn expand_env_str<F>(input: &str, context: &str, lookup: &F) -> Result<String, ScenarioError>
where
    F: Fn(&str) -> Option<String>,
{
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(dollar) = rest.find('$') {
        out.push_str(&rest[..dollar]);
        let after = &rest[dollar..];
        if let Some(tail) = after.strip_prefix("$${") {
            out.push_str("${");
            rest = tail;
        } else if let Some(tail) = after.strip_prefix("${") {
            let Some(close) = tail.find('}') else {
                return Err(ScenarioError::InvalidEnvVar {
                    context: context.to_string(),
                    raw: input.to_string(),
                    reason: "unclosed `${...}`".to_string(),
                });
            };
            let expr = &tail[..close];
            let (var, default) = match expr.split_once(":-") {
                Some((v, d)) => (v, Some(d)),
                None => (expr, None),
            };
            if var.is_empty() {
                return Err(ScenarioError::InvalidEnvVar {
                    context: context.to_string(),
                    raw: input.to_string(),
                    reason: "empty variable name".to_string(),
                });
            }
            match lookup(var) {
                Some(val) if !val.is_empty() || default.is_none() => out.push_str(&val),
                _ => match default {
                    Some(d) => out.push_str(d),
                    None => {
                        return Err(ScenarioError::UnsetEnvVar {
                            context: context.to_string(),
                            name: var.to_string(),
                        });
                    }
                },
            }
            rest = &tail[close + 1..];
        } else {
            out.push('$');
            rest = &after[1..];
        }
    }
    out.push_str(rest);
    Ok(out)
}

fn closest_name(name: &str, candidates: &[&str]) -> Option<String> {
    let mut closest: Option<(&str, usize)> = None;
    for &candidate in candidates {
        let distance = edit_distance(name, candidate);
        if distance <= 2 && closest.is_none_or(|(_, best)| distance < best) {
            closest = Some((candidate, distance));
        }
    }
    closest.map(|(candidate, _)| candidate.to_string())
}

fn edit_distance(left: &str, right: &str) -> usize {
    let left: Vec<_> = left.chars().collect();
    let right: Vec<_> = right.chars().collect();
    let mut previous: Vec<_> = (0..=right.len()).collect();
    for (i, left_char) in left.iter().enumerate() {
        let mut current = vec![i + 1; right.len() + 1];
        for (j, right_char) in right.iter().enumerate() {
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + usize::from(left_char != right_char));
        }
        previous = current;
    }
    previous[right.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
accounts = ["alice", "bob"]

[[tokens]]
name = "usdc"
admin = "alice"
mint = { bob = 1_000 }

[[contracts]]
name = "counter"
wasm = "counter.wasm"

[[calls]]
name = "increment"
contract = "counter"
function = "increment"
args = ["u32:1"]
repeat = 3

[[calls]]
name = "transfer"
contract = "usdc"
function = "transfer"
args = ["@bob", "@alice", "i128:10"]
"#;

    #[test]
    fn parses_a_full_scenario() {
        let s = Scenario::parse(GOOD).unwrap();
        assert_eq!(s.accounts, ["alice", "bob"]);
        assert_eq!(s.tokens[0].mint["bob"], 1_000);
        assert_eq!(s.calls[0].repeat, 3);
        assert_eq!(s.calls[1].repeat, 1);
        assert_eq!(s.calls[1].expect, Expect::Ok);
        assert_eq!(s.ledger.timestamp, 1_700_000_000);
    }

    #[test]
    fn mint_amounts_are_integers_or_strings() {
        let s = Scenario::parse(
            r#"
accounts = ["alice", "bob"]

[[tokens]]
name = "usdc"
admin = "alice"
mint = { alice = 1_000, bob = "100_000_000_000_000_000_000" }

[[calls]]
name = "decimals"
contract = "usdc"
function = "decimals"
"#,
        )
        .unwrap();
        assert_eq!(s.tokens[0].mint["alice"], 1_000);
        assert_eq!(s.tokens[0].mint["bob"], 100_000_000_000_000_000_000);

        let err = Scenario::parse(
            r#"
accounts = ["alice"]

[[tokens]]
name = "usdc"
admin = "alice"
mint = { alice = "lots" }

[[calls]]
name = "decimals"
contract = "usdc"
function = "decimals"
"#,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("`lots` is not a valid i128"), "{err}");
    }

    fn err(text: &str) -> String {
        Scenario::parse(text).unwrap_err().to_string()
    }

    #[test]
    fn rejects_unknown_fields() {
        let e = err("[[calls]]\nname = \"a\"\ncontract = \"c\"\nfunction = \"f\"\nrepet = 2\n");
        assert!(e.contains("unknown field `repet`"), "{e}");
    }

    #[test]
    fn rejects_duplicate_names() {
        assert!(err(&GOOD.replace("\"bob\"]", "\"alice\"]")).contains("`alice` is used twice"));
        let twice = format!(
            "{GOOD}\n[[calls]]\nname = \"increment\"\ncontract = \"counter\"\nfunction = \"get\"\n"
        );
        assert!(err(&twice).contains("`increment` is used twice"));
    }

    #[test]
    fn rejects_unknown_references() {
        assert!(
            err(&GOOD.replace("contract = \"counter\"", "contract = \"nope\"")).contains("`nope`")
        );
        assert!(err(&GOOD.replace("\"@alice\"", "\"@carol\"")).contains("`carol`"));
        assert!(err(&GOOD.replace("admin = \"alice\"", "admin = \"zed\"")).contains("`zed`"));
    }

    #[test]
    fn suggests_close_unknown_names_only() {
        let close = err(&GOOD.replace("\"@alice\"", "\"@alcie\""));
        assert!(close.contains("did you mean `alice`?"), "{close}");

        let unrelated = err(&GOOD.replace("\"@alice\"", "\"@carol\""));
        assert!(!unrelated.contains("did you mean"), "{unrelated}");
    }

    #[test]
    fn rejects_bad_arguments_and_functions() {
        assert!(err(&GOOD.replace("u32:1", "u32:x")).contains("call `increment`"));
        assert!(
            err(&GOOD.replace("function = \"increment\"", "function = \"in-crement\""))
                .contains("not a valid function name")
        );
        assert!(
            err(&GOOD.replace("repeat = 3", "repeat = 0")).contains("repeat must be at least 1")
        );
    }

    #[test]
    fn requires_calls() {
        assert!(err("accounts = []\ncalls = []\n").contains("no calls"));
    }

    #[test]
    fn resolves_wasm_relative_to_the_file() {
        let mut s = Scenario::parse(GOOD).unwrap();
        s.root = PathBuf::from("bench");
        assert_eq!(
            s.wasm_path(&s.contracts[0]),
            PathBuf::from("bench").join("counter.wasm")
        );
    }

    #[test]
    fn expands_env_vars_in_wasm_constructor_and_call_args() {
        let toml = r#"
accounts = ["alice"]

[[contracts]]
name = "counter"
wasm = "${WASM_DIR}/counter.wasm"
constructor = ["u32:${INIT_COUNT:-10}", "string:$${LITERAL}"]

[[calls]]
name = "increment"
contract = "counter"
function = "increment"
args = ["u32:${STEP:-1}", "string:prefix-$${KEEP}-${TAG:-dev}"]
"#;
        let s = Scenario::parse_with_env(toml, |k| match k {
            "WASM_DIR" => Some("target/release".into()),
            "STEP" => Some("5".into()),
            "TAG" => Some(String::new()),
            _ => None,
        })
        .unwrap();

        assert_eq!(
            s.contracts[0].wasm,
            PathBuf::from("target/release/counter.wasm")
        );
        assert_eq!(
            s.contracts[0].constructor,
            vec!["u32:10", "string:${LITERAL}"]
        );
        assert_eq!(s.calls[0].args, vec!["u32:5", "string:prefix-${KEEP}-dev"]);
    }

    #[test]
    fn unset_or_malformed_env_var_is_a_scenario_error() {
        let toml = r#"
[[contracts]]
name = "counter"
wasm = "${MISSING_DIR}/counter.wasm"

[[calls]]
name = "increment"
contract = "counter"
function = "increment"
"#;
        let e = Scenario::parse_with_env(toml, |_| None)
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("MISSING_DIR") && e.contains("contract `counter` wasm"),
            "{e}"
        );

        let unclosed = toml.replace("${MISSING_DIR}", "${UNCLOSED");
        let e2 = Scenario::parse_with_env(&unclosed, |_| None)
            .unwrap_err()
            .to_string();
        assert!(e2.contains("unclosed"), "{e2}");
    }
}
