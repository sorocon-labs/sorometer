//! The scenario file, `sorometer.toml` by default.

use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Deserializer};
use thiserror::Error;

use crate::args::{is_symbol, parse_arg, Arg, ArgError};

// === Types

#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    /// The ledger at the start.
    #[serde(default)]
    pub ledger: LedgerSpec,
    /// Accounts to generate, referred to as `@name` in arguments.
    #[serde(default)]
    pub accounts: Vec<String>,
    /// Stellar Asset Contracts to deploy, referred to as `@name`.
    #[serde(default)]
    pub tokens: Vec<TokenSpec>,
    /// Contracts to deploy from WASM, referred to as `@name`.
    #[serde(default)]
    pub contracts: Vec<ContractSpec>,
    /// The calls to measure, in order.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub calls: Vec<Call>,
    /// Directory the scenario was loaded from; WASM paths are relative to it.
    #[serde(skip)]
    pub root: PathBuf,
}

#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct LedgerSpec {
    /// Ledger time at the start, in Unix seconds.
    #[serde(default = "LedgerSpec::default_timestamp")]
    pub timestamp: u64,
    /// Ledger sequence at the start.
    #[serde(default = "LedgerSpec::default_sequence")]
    pub sequence: u32,
    /// Minimum TTL in ledgers for new persistent entries.
    #[serde(default = "LedgerSpec::default_min_persistent_entry_ttl")]
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    pub min_persistent_entry_ttl: u32,
    /// Minimum TTL in ledgers for new temporary entries.
    #[serde(default = "LedgerSpec::default_min_temp_entry_ttl")]
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    pub min_temp_entry_ttl: u32,
    /// Maximum TTL in ledgers for any entry.
    #[serde(default = "LedgerSpec::default_max_entry_ttl")]
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    pub max_entry_ttl: u32,
}

impl LedgerSpec {
    // Stellar Mainnet state archival TTL settings (from `stellar network
    // settings --network mainnet` and https://lab.stellar.org/network-limits,
    // documented at
    // https://developers.stellar.org/docs/learn/encyclopedia/storage/state-archival):
    // - min_persistent_entry_ttl: 2,073,600 ledgers (~120 days at 5s/ledger)
    // - min_temp_entry_ttl: 17,280 ledgers (~1 day at 5s/ledger)
    // - max_entry_ttl: 3,110,400 ledgers (~180 days at 5s/ledger)
    pub const DEFAULT_MIN_PERSISTENT_ENTRY_TTL: u32 = 2_073_600;
    pub const DEFAULT_MIN_TEMP_ENTRY_TTL: u32 = 17_280;
    pub const DEFAULT_MAX_ENTRY_TTL: u32 = 3_110_400;

    fn default_timestamp() -> u64 {
        1_700_000_000
    }
    fn default_sequence() -> u32 {
        1_000
    }
    fn default_min_persistent_entry_ttl() -> u32 {
        Self::DEFAULT_MIN_PERSISTENT_ENTRY_TTL
    }
    fn default_min_temp_entry_ttl() -> u32 {
        Self::DEFAULT_MIN_TEMP_ENTRY_TTL
    }
    fn default_max_entry_ttl() -> u32 {
        Self::DEFAULT_MAX_ENTRY_TTL
    }

    fn validate(&self) -> Result<(), ScenarioError> {
        if self.min_persistent_entry_ttl == 0 {
            return Err(ScenarioError::InvalidLedgerTtl(
                "min_persistent_entry_ttl must be at least 1".into(),
            ));
        }
        if self.min_temp_entry_ttl == 0 {
            return Err(ScenarioError::InvalidLedgerTtl(
                "min_temp_entry_ttl must be at least 1".into(),
            ));
        }
        if self.max_entry_ttl == 0 {
            return Err(ScenarioError::InvalidLedgerTtl(
                "max_entry_ttl must be at least 1".into(),
            ));
        }
        if self.min_persistent_entry_ttl > self.max_entry_ttl {
            return Err(ScenarioError::InvalidLedgerTtl(format!(
                "min_persistent_entry_ttl ({}) cannot exceed max_entry_ttl ({})",
                self.min_persistent_entry_ttl, self.max_entry_ttl
            )));
        }
        if self.min_temp_entry_ttl > self.max_entry_ttl {
            return Err(ScenarioError::InvalidLedgerTtl(format!(
                "min_temp_entry_ttl ({}) cannot exceed max_entry_ttl ({})",
                self.min_temp_entry_ttl, self.max_entry_ttl
            )));
        }
        Ok(())
    }
}

impl Default for LedgerSpec {
    fn default() -> Self {
        LedgerSpec {
            timestamp: Self::default_timestamp(),
            sequence: Self::default_sequence(),
            min_persistent_entry_ttl: Self::default_min_persistent_entry_ttl(),
            min_temp_entry_ttl: Self::default_min_temp_entry_ttl(),
            max_entry_ttl: Self::default_max_entry_ttl(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TokenSpec {
    /// Unique among accounts, tokens and contracts.
    pub name: String,
    /// Account that administers the token; must be listed in `accounts`.
    pub admin: String,
    /// Balances to mint, by account name, in the token's smallest unit.
    /// Each is a TOML integer or, for amounts above `i64::MAX`, a string
    /// such as `"100_000_000_000_000_000_000"`.
    #[serde(default, deserialize_with = "mint_amounts")]
    #[cfg_attr(feature = "schema", schemars(with = "BTreeMap<String, Amount>"))]
    pub mint: BTreeMap<String, i128>,
}

/// A mint amount as written: TOML integers stop at `i64::MAX`, so larger
/// balances are written as strings.
#[derive(Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
enum Amount {
    Int(i64),
    Text(
        #[cfg_attr(
            feature = "schema",
            schemars(regex(pattern = r"^_*[+-]?_*[0-9][0-9_]*$"))
        )]
        String,
    ),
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
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ContractSpec {
    /// Unique among accounts, tokens and contracts.
    pub name: String,
    /// Path to the contract WASM, relative to the scenario file.
    pub wasm: PathBuf,
    /// Constructor arguments, in the same `type:value` form as call arguments.
    #[serde(default)]
    pub constructor: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Expect {
    /// The call is expected to succeed.
    #[default]
    Ok,
    /// The call is expected to fail; its failure path is what gets measured.
    Error,
}

#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(try_from = "CallRaw")]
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
    /// Text the failure message must contain. Setting it implies
    /// `expect = "error"`.
    #[serde(default)]
    pub expect_error: Option<String>,
}

/// `Call` as written in the file. Its comments are the descriptions in the
/// JSON Schema.
#[derive(Deserialize)]
#[cfg_attr(
    feature = "schema",
    derive(schemars::JsonSchema),
    schemars(rename = "Call", description = "A call to measure.")
)]
#[serde(deny_unknown_fields)]
struct CallRaw {
    /// Unique name; budgets and baselines refer to the call by it.
    name: String,
    /// The contract or token to call.
    contract: String,
    /// Name of the contract function.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = r"^[A-Za-z0-9_]{1,32}$")))]
    function: String,
    /// Arguments such as `u32:1`, `i128:1_000_000`, `symbol:hello` or `@alice`.
    #[serde(default)]
    args: Vec<String>,
    /// Run the call this many times and measure the last run.
    #[serde(default = "Call::default_repeat")]
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    repeat: u32,
    /// Time to move the ledger clock forward before each run: seconds, or a
    /// duration such as `"30s"` or `"1d 12h"`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "AdvanceSecondsInput"))]
    advance_seconds: Option<AdvanceSecondsInput>,
    /// Whether the call should succeed. `ok` unless `expect_error` is set.
    // `None` when the key is left out, so `expect_error` can imply an error.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Expect"))]
    expect: Option<Expect>,
    /// Text the failure message must contain. Implies `expect = "error"`.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "String", regex(pattern = r"\S")))]
    expect_error: Option<String>,
}

#[derive(Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
enum AdvanceSecondsInput {
    Integer(u64),
    Duration(
        #[cfg_attr(
            feature = "schema",
            schemars(regex(pattern = r"^\s*[0-9]+[smhd](\s+[0-9]+[smhd])*\s*$"))
        )]
        String,
    ),
}

impl Call {
    fn default_repeat() -> u32 {
        1
    }
}

impl TryFrom<CallRaw> for Call {
    type Error = String;

    fn try_from(raw: CallRaw) -> Result<Self, Self::Error> {
        let advance_seconds = match raw.advance_seconds {
            None => 0,
            Some(AdvanceSecondsInput::Integer(seconds)) => seconds,
            Some(AdvanceSecondsInput::Duration(value)) => {
                parse_advance_duration(&raw.name, &value)?
            }
        };
        Ok(Call {
            name: raw.name,
            contract: raw.contract,
            function: raw.function,
            args: raw.args,
            repeat: raw.repeat,
            advance_seconds,
            expect: raw.expect.unwrap_or(if raw.expect_error.is_some() {
                Expect::Error
            } else {
                Expect::Ok
            }),
            expect_error: raw.expect_error,
        })
    }
}

fn parse_advance_duration(call: &str, value: &str) -> Result<u64, String> {
    let invalid = || {
        format!(
            "call `{call}`: invalid advance_seconds `{value}`; use durations such as `30s`, `5m`, `2h` or `1d 12h`"
        )
    };
    let mut total = 0u64;
    let mut found = false;

    for part in value.split_whitespace() {
        found = true;
        let Some(unit) = part.as_bytes().last().copied() else {
            return Err(invalid());
        };
        let multiplier = match unit {
            b's' => 1,
            b'm' => 60,
            b'h' => 60 * 60,
            b'd' => 24 * 60 * 60,
            _ => return Err(invalid()),
        };
        let amount = &part[..part.len() - 1];
        if amount.is_empty() || !amount.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(invalid());
        }
        let amount = amount.parse::<u64>().map_err(|_| invalid())?;
        total = amount
            .checked_mul(multiplier)
            .and_then(|seconds| total.checked_add(seconds))
            .ok_or_else(|| format!("call `{call}`: advance_seconds `{value}` overflows"))?;
    }

    if !found {
        return Err(invalid());
    }
    Ok(total)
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
    #[error("the scenario has no calls")]
    NoCalls,
    #[error("ledger: {0}")]
    InvalidLedgerTtl(String),
    #[error("call `{0}`: expect_error needs the call to fail, so it can't be combined with expect = \"ok\"")]
    ExpectErrorWithOk(String),
    #[error("call `{0}`: expect_error is empty; give the text the failure message must contain")]
    EmptyExpectError(String),
    #[error("{context}: environment variable `{name}` is not set")]
    UnsetEnvVar { context: String, name: String },
    #[error("{context}: environment variable `{name}` is not valid UTF-8")]
    InvalidEnvUnicode { context: String, name: String },
    #[error("{context}: invalid environment variable `{expr}` ({reason})")]
    InvalidEnvSyntax {
        context: String,
        expr: String,
        reason: String,
    },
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

    /// Parses and validates a scenario. WASM paths are resolved later, against
    /// `root`.
    pub fn parse(text: &str) -> Result<Scenario, ScenarioError> {
        Self::parse_with_env(text, |name| env::var(name))
    }

    fn parse_with_env<F>(text: &str, mut lookup: F) -> Result<Scenario, ScenarioError>
    where
        F: FnMut(&str) -> Result<String, env::VarError>,
    {
        let mut scenario: Scenario =
            toml::from_str(text).map_err(|source| ScenarioError::Parse {
                path: PathBuf::new(),
                source: Box::new(source),
            })?;
        scenario.expand_env(&mut lookup)?;
        scenario.validate()?;
        Ok(scenario)
    }

    fn expand_env<F>(&mut self, lookup: &mut F) -> Result<(), ScenarioError>
    where
        F: FnMut(&str) -> Result<String, env::VarError>,
    {
        for contract in &mut self.contracts {
            let wasm_context = format!("contract `{}` wasm", contract.name);
            let wasm = contract.wasm.to_string_lossy().into_owned();
            contract.wasm = PathBuf::from(expand_str(&wasm, &wasm_context, lookup)?);

            let ctor_context = format!("contract `{}` constructor", contract.name);
            for arg in &mut contract.constructor {
                *arg = expand_str(arg, &ctor_context, lookup)?;
            }
        }
        for call in &mut self.calls {
            let call_context = format!("call `{}`", call.name);
            for arg in &mut call.args {
                *arg = expand_str(arg, &call_context, lookup)?;
            }
        }
        Ok(())
    }

    pub fn wasm_path(&self, contract: &ContractSpec) -> PathBuf {
        self.root.join(&contract.wasm)
    }

    /// One warning for each account, token or contract that nothing in the
    /// scenario refers to. Expects a validated scenario, which `load` and
    /// `parse` return.
    pub fn warnings(&self) -> Vec<String> {
        let used = self.referenced_names();
        let accounts = self.accounts.iter().map(|name| ("account", name));
        let tokens = self.tokens.iter().map(|t| ("token", &t.name));
        let contracts = self.contracts.iter().map(|c| ("contract", &c.name));
        accounts
            .chain(tokens)
            .chain(contracts)
            .filter(|(_, name)| !used.contains(*name))
            .map(|(kind, name)| {
                format!("{kind} `{name}` is defined but nothing in the scenario uses it")
            })
            .collect()
    }

    /// Names used as a call's contract, an `@name` argument, a token admin or
    /// a mint recipient.
    fn referenced_names(&self) -> HashSet<String> {
        let mut used = HashSet::new();
        for token in &self.tokens {
            used.insert(token.admin.clone());
            used.extend(token.mint.keys().cloned());
        }
        used.extend(self.calls.iter().map(|call| call.contract.clone()));
        let constructor_args = self.contracts.iter().flat_map(|c| &c.constructor);
        let call_args = self.calls.iter().flat_map(|c| &c.args);
        for text in constructor_args.chain(call_args) {
            if let Ok(Arg::Address(name)) = parse_arg(text) {
                used.insert(name);
            }
        }
        used
    }

    fn validate(&self) -> Result<(), ScenarioError> {
        self.ledger.validate()?;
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
            if let Some(text) = &call.expect_error {
                if call.expect == Expect::Ok {
                    return Err(ScenarioError::ExpectErrorWithOk(call.name.clone()));
                }
                if text.trim().is_empty() {
                    return Err(ScenarioError::EmptyExpectError(call.name.clone()));
                }
            }
            check_args(format!("call `{}`", call.name), &call.args)?;
        }
        Ok(())
    }
}

fn find_closing_brace(s: &str) -> Option<usize> {
    let mut depth = 1usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
}

/// How deep defaults may be nested, as in `${A:-${B:-c}}`. Each level is a
/// recursive call, so without a limit a scenario could overflow the stack.
const MAX_ENV_DEPTH: usize = 32;

fn expand_str<F>(input: &str, context: &str, lookup: &mut F) -> Result<String, ScenarioError>
where
    F: FnMut(&str) -> Result<String, env::VarError>,
{
    expand_nested(input, context, lookup, 0)
}

fn expand_nested<F>(
    input: &str,
    context: &str,
    lookup: &mut F,
    depth: usize,
) -> Result<String, ScenarioError>
where
    F: FnMut(&str) -> Result<String, env::VarError>,
{
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(dollar) = rest.find('$') {
        out.push_str(&rest[..dollar]);
        rest = &rest[dollar..];

        if let Some(after_escape) = rest.strip_prefix("$${") {
            out.push_str("${");
            rest = after_escape;
            continue;
        }

        let Some(after_open) = rest.strip_prefix("${") else {
            out.push('$');
            rest = &rest[1..];
            continue;
        };

        let Some(close) = find_closing_brace(after_open) else {
            return Err(ScenarioError::InvalidEnvSyntax {
                context: context.to_string(),
                expr: rest.to_string(),
                reason: "unclosed `${...}`".to_string(),
            });
        };

        let inner = &after_open[..close];
        rest = &after_open[close + 1..];

        let (name, default) = match inner.split_once(":-") {
            Some((name, default)) => (name, Some(default)),
            None => (inner, None),
        };
        if name.is_empty() {
            return Err(ScenarioError::InvalidEnvSyntax {
                context: context.to_string(),
                expr: format!("${{{inner}}}"),
                reason: "empty variable name".to_string(),
            });
        }

        match lookup(name) {
            Ok(val) if default.is_none() || !val.is_empty() => out.push_str(&val),
            Ok(_) | Err(env::VarError::NotPresent) => {
                let Some(default) = default else {
                    return Err(ScenarioError::UnsetEnvVar {
                        context: context.to_string(),
                        name: name.to_string(),
                    });
                };
                if depth == MAX_ENV_DEPTH {
                    return Err(ScenarioError::InvalidEnvSyntax {
                        context: context.to_string(),
                        expr: name.to_string(),
                        reason: format!("defaults are nested more than {MAX_ENV_DEPTH} deep"),
                    });
                }
                out.push_str(&expand_nested(default, context, lookup, depth + 1)?);
            }
            Err(env::VarError::NotUnicode(_)) => {
                return Err(ScenarioError::InvalidEnvUnicode {
                    context: context.to_string(),
                    name: name.to_string(),
                });
            }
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
    fn accepts_integer_and_unit_durations_for_advance_seconds() {
        let text = GOOD
            .replace("repeat = 3", "repeat = 3\nadvance_seconds = \"1d 12h\"")
            .replace(
                "function = \"transfer\"",
                "function = \"transfer\"\nadvance_seconds = 90",
            );
        let scenario = Scenario::parse(&text).unwrap();
        assert_eq!(scenario.calls[0].advance_seconds, 129_600);
        assert_eq!(scenario.calls[1].advance_seconds, 90);
    }

    #[test]
    fn rejects_unknown_units_and_duration_overflow_with_call_name() {
        let unknown = err(&GOOD.replace(
            "function = \"increment\"",
            "function = \"increment\"\nadvance_seconds = \"2w\"",
        ));
        assert!(unknown.contains("call `increment`"), "{unknown}");
        assert!(unknown.contains("invalid advance_seconds"), "{unknown}");

        let overflow = err(&GOOD.replace(
            "function = \"increment\"",
            "function = \"increment\"\nadvance_seconds = \"18446744073709551615d\"",
        ));
        assert!(overflow.contains("call `increment`"), "{overflow}");
        assert!(overflow.contains("overflows"), "{overflow}");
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
    fn expect_error_implies_an_expected_failure() {
        let text = GOOD.replace(
            "args = [\"u32:1\"]",
            "args = [\"u32:1\"]\nexpect_error = \"Error(Contract, #3)\"",
        );
        let s = Scenario::parse(&text).unwrap();
        assert_eq!(s.calls[0].expect, Expect::Error);
        assert_eq!(
            s.calls[0].expect_error.as_deref(),
            Some("Error(Contract, #3)")
        );
        assert_eq!(s.calls[1].expect, Expect::Ok);
        assert_eq!(s.calls[1].expect_error, None);

        let explicit = text.replace("repeat = 3", "repeat = 3\nexpect = \"error\"");
        assert_eq!(
            Scenario::parse(&explicit).unwrap().calls[0].expect,
            Expect::Error
        );
    }

    #[test]
    fn rejects_expect_error_with_expect_ok_or_empty_text() {
        let both = err(&GOOD.replace(
            "args = [\"u32:1\"]",
            "args = [\"u32:1\"]\nexpect = \"ok\"\nexpect_error = \"#3\"",
        ));
        assert!(both.contains("call `increment`"), "{both}");
        assert!(
            both.contains("can't be combined with expect = \"ok\""),
            "{both}"
        );

        let empty = err(&GOOD.replace(
            "args = [\"u32:1\"]",
            "args = [\"u32:1\"]\nexpect_error = \"  \"",
        ));
        assert!(empty.contains("expect_error is empty"), "{empty}");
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
    fn expands_env_vars_and_defaults_in_wasm_constructor_and_call_args() {
        let text = r#"
accounts = ["alice"]

[[tokens]]
name = "usdc"
admin = "alice"

[[contracts]]
name = "vault"
wasm = "${WASM_DIR:-target}/vault.wasm"
constructor = ["@usdc", "i128:${CAP:-500}", "string:$${KEEP}"]

[[calls]]
name = "deposit"
contract = "vault"
function = "deposit"
args = ["@alice", "i128:${AMOUNT:-100}", "string:${NOTE:-${FALLBACK:-default note}}"]
"#;

        let vars: std::collections::HashMap<&str, &str> = [
            ("WASM_DIR", "out/wasm"),
            ("CAP", "2_000"),
            ("AMOUNT", ""),
            ("FALLBACK", "from nested default"),
        ]
        .into_iter()
        .collect();
        let s = Scenario::parse_with_env(text, |name| {
            vars.get(name)
                .map(|v| (*v).to_string())
                .ok_or(env::VarError::NotPresent)
        })
        .unwrap();

        assert_eq!(s.contracts[0].wasm, PathBuf::from("out/wasm/vault.wasm"));
        assert_eq!(
            s.contracts[0].constructor,
            vec!["@usdc", "i128:2_000", "string:${KEEP}"]
        );
        assert_eq!(
            s.calls[0].args,
            vec!["@alice", "i128:100", "string:from nested default"]
        );

        let defaults = Scenario::parse_with_env(text, |_| Err(env::VarError::NotPresent)).unwrap();
        assert_eq!(
            defaults.contracts[0].wasm,
            PathBuf::from("target/vault.wasm")
        );
        assert_eq!(
            defaults.contracts[0].constructor,
            vec!["@usdc", "i128:500", "string:${KEEP}"]
        );
        assert_eq!(
            defaults.calls[0].args,
            vec!["@alice", "i128:100", "string:default note"]
        );
    }

    /// This used to overflow the stack, which no caller can catch.
    #[test]
    fn deeply_nested_defaults_are_an_error() {
        let nested = |levels: usize| {
            let text = format!("{}x{}", "${A:-".repeat(levels), "}".repeat(levels));
            expand_str(&text, "call `a`", &mut |_| Err(env::VarError::NotPresent))
        };
        assert_eq!(nested(MAX_ENV_DEPTH).unwrap(), "x");
        for levels in [MAX_ENV_DEPTH + 1, 10_000] {
            let error = nested(levels).unwrap_err().to_string();
            assert!(error.contains("nested more than 32 deep"), "{error}");
        }
    }

    #[test]
    fn unset_env_var_without_default_is_a_scenario_error_naming_it() {
        let missing_wasm = r#"
[[contracts]]
name = "counter"
wasm = "${WASM_PATH}"

[[calls]]
name = "inc"
contract = "counter"
function = "increment"
"#;
        let err = Scenario::parse_with_env(missing_wasm, |_| Err(env::VarError::NotPresent))
            .unwrap_err()
            .to_string();
        assert!(err.contains("contract `counter` wasm"), "{err}");
        assert!(err.contains("WASM_PATH"), "{err}");

        let missing_ctor = r#"
[[contracts]]
name = "counter"
wasm = "counter.wasm"
constructor = ["u32:${INIT_COUNT}"]

[[calls]]
name = "inc"
contract = "counter"
function = "increment"
"#;
        let err = Scenario::parse_with_env(missing_ctor, |_| Err(env::VarError::NotPresent))
            .unwrap_err()
            .to_string();
        assert!(err.contains("contract `counter` constructor"), "{err}");
        assert!(err.contains("INIT_COUNT"), "{err}");

        let missing_arg = r#"
[[contracts]]
name = "counter"
wasm = "counter.wasm"

[[calls]]
name = "inc"
contract = "counter"
function = "increment"
args = ["u32:${STEP}"]
"#;
        let err = Scenario::parse_with_env(missing_arg, |_| Err(env::VarError::NotPresent))
            .unwrap_err()
            .to_string();
        assert!(err.contains("call `inc`"), "{err}");
        assert!(err.contains("STEP"), "{err}");

        let real_env_err = Scenario::parse(
            r#"
[[contracts]]
name = "counter"
wasm = "${SOROMETER_DEFINITELY_UNSET_ENV_VAR_98}"

[[calls]]
name = "inc"
contract = "counter"
function = "increment"
"#,
        )
        .unwrap_err()
        .to_string();
        assert!(
            real_env_err.contains("SOROMETER_DEFINITELY_UNSET_ENV_VAR_98"),
            "{real_env_err}"
        );
    }

    #[test]
    fn escaped_dollar_brace_is_literal_and_expansion_never_alters_toml_keys() {
        let escaped = Scenario::parse_with_env(
            r#"
[[contracts]]
name = "counter"
wasm = "$${DIR}/counter.wasm"

[[calls]]
name = "inc"
contract = "counter"
function = "increment"
args = ["string:$${NOT_A_VAR} $plain"]
"#,
            |_| Err(env::VarError::NotPresent),
        )
        .unwrap();
        assert_eq!(
            escaped.contracts[0].wasm,
            PathBuf::from("${DIR}/counter.wasm")
        );
        assert_eq!(escaped.calls[0].args, vec!["string:${NOT_A_VAR} $plain"]);

        // Values expanded after TOML parsing stay inside their string value.
        let quoted = Scenario::parse_with_env(
            r#"
[[contracts]]
name = "counter"
wasm = "counter.wasm"

[[calls]]
name = "inc"
contract = "counter"
function = "increment"
args = ["string:${PAYLOAD}"]
"#,
            |_| Ok("\"\n[evil]\nkey = 1".into()),
        )
        .unwrap();
        assert_eq!(quoted.calls[0].args, vec!["string:\"\n[evil]\nkey = 1"]);

        // Keys are never expanded.
        let key_err = Scenario::parse_with_env(
            r#"
[[contracts]]
name = "counter"
wasm = "counter.wasm"

[[calls]]
name = "inc"
contract = "counter"
function = "increment"
"${EXTRA_KEY}" = 1
"#,
            |_| Ok("repeat".into()),
        )
        .unwrap_err()
        .to_string();
        assert!(
            key_err.contains("unknown field `${EXTRA_KEY}`"),
            "{key_err}"
        );

        // Invalid syntax errors name the element.
        let unclosed = Scenario::parse_with_env(
            r#"
[[contracts]]
name = "counter"
wasm = "${UNCLOSED"

[[calls]]
name = "inc"
contract = "counter"
function = "increment"
"#,
            |_| Err(env::VarError::NotPresent),
        )
        .unwrap_err()
        .to_string();
        assert!(unclosed.contains("unclosed"), "{unclosed}");

        let empty_name = Scenario::parse_with_env(
            r#"
[[contracts]]
name = "counter"
wasm = "${:-fallback}"

[[calls]]
name = "inc"
contract = "counter"
function = "increment"
"#,
            |_| Err(env::VarError::NotPresent),
        )
        .unwrap_err()
        .to_string();
        assert!(empty_name.contains("empty variable name"), "{empty_name}");
    }

    fn warnings(text: &str) -> Vec<String> {
        Scenario::parse(text).unwrap().warnings()
    }

    #[test]
    fn warns_about_each_unused_name_and_its_kind() {
        assert!(warnings(GOOD).is_empty());

        let extra = GOOD.replace("\"bob\"]", "\"bob\", \"carol\"]")
            + r#"
[[tokens]]
name = "eurc"
admin = "alice"

[[contracts]]
name = "old"
wasm = "old.wasm"
"#;
        assert_eq!(
            warnings(&extra),
            [
                "account `carol` is defined but nothing in the scenario uses it",
                "token `eurc` is defined but nothing in the scenario uses it",
                "contract `old` is defined but nothing in the scenario uses it",
            ]
        );
    }

    #[test]
    fn token_admins_and_mint_recipients_count_as_used() {
        let text = r#"
accounts = ["issuer", "holder"]

[[tokens]]
name = "usdc"
admin = "issuer"
mint = { holder = 1_000 }

[[calls]]
name = "decimals"
contract = "usdc"
function = "decimals"
"#;
        assert!(warnings(text).is_empty());
        assert_eq!(
            warnings(&text.replace("mint = { holder = 1_000 }", "")),
            ["account `holder` is defined but nothing in the scenario uses it"]
        );
    }

    #[test]
    fn constructor_and_call_arguments_count_as_used() {
        let text = r#"
accounts = ["owner", "alice"]

[[contracts]]
name = "registry"
wasm = "registry.wasm"

[[contracts]]
name = "vault"
wasm = "vault.wasm"
constructor = ["@registry", "address:owner"]

[[calls]]
name = "balance"
contract = "vault"
function = "balance"
args = ["@alice"]
"#;
        assert!(warnings(text).is_empty());
        // Text that only looks like a name is not a reference.
        assert_eq!(
            warnings(&text.replace("@alice", "string:@alice")),
            ["account `alice` is defined but nothing in the scenario uses it"]
        );
    }

    #[test]
    fn ledger_ttl_defaults_match_mainnet() {
        let scenario = Scenario::parse(
            r#"
accounts = ["alice"]
[[tokens]]
name = "usdc"
admin = "alice"
[[calls]]
name = "decimals"
contract = "usdc"
function = "decimals"
"#,
        )
        .unwrap();
        assert_eq!(scenario.ledger.min_persistent_entry_ttl, 2_073_600);
        assert_eq!(scenario.ledger.min_temp_entry_ttl, 17_280);
        assert_eq!(scenario.ledger.max_entry_ttl, 3_110_400);
    }

    #[test]
    fn ledger_ttl_rejects_zero_and_min_above_max() {
        let parse = |ledger: &str| {
            Scenario::parse(&format!(
                r#"
accounts = ["alice"]
[ledger]
{ledger}
[[tokens]]
name = "usdc"
admin = "alice"
[[calls]]
name = "decimals"
contract = "usdc"
function = "decimals"
"#
            ))
        };

        for (ledger, expected) in [
            ("min_persistent_entry_ttl = 0", "min_persistent_entry_ttl"),
            ("min_temp_entry_ttl = 0", "min_temp_entry_ttl"),
            ("max_entry_ttl = 0", "max_entry_ttl"),
            (
                "min_persistent_entry_ttl = 500\nmax_entry_ttl = 400",
                "min_persistent_entry_ttl (500) cannot exceed max_entry_ttl (400)",
            ),
            (
                "min_temp_entry_ttl = 500\nmin_persistent_entry_ttl = 100\nmax_entry_ttl = 400",
                "min_temp_entry_ttl (500) cannot exceed max_entry_ttl (400)",
            ),
            (
                "max_entry_ttl = 1_000",
                "min_persistent_entry_ttl (2073600) cannot exceed max_entry_ttl (1000)",
            ),
        ] {
            let err = parse(ledger).unwrap_err().to_string();
            assert!(err.contains(expected), "{ledger}: {err}");
        }

        // Equal min and max is valid.
        let ok =
            parse("min_persistent_entry_ttl = 100\nmin_temp_entry_ttl = 100\nmax_entry_ttl = 100")
                .unwrap();
        assert_eq!(ok.ledger.min_persistent_entry_ttl, 100);
        assert_eq!(ok.ledger.min_temp_entry_ttl, 100);
        assert_eq!(ok.ledger.max_entry_ttl, 100);
    }
}
