//! Call arguments written as `type:value` strings, for example `u32:1`,
//! `i128:1_000_000`, `symbol:hello` or `@alice`.

use std::collections::HashMap;

use soroban_sdk::{
    Address, Bytes, Env, IntoVal, Map as SorobanMap, String as SorobanString, Symbol, Val,
    Vec as SorobanVec, I256, U256,
};
use thiserror::Error;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Arg {
    U32(u32),
    I32(i32),
    U64(u64),
    I64(i64),
    U128(u128),
    I128(i128),
    /// Big-endian bytes of the value.
    U256([u8; 32]),
    /// Big-endian two's complement bytes of the value.
    I256([u8; 32]),
    Bool(bool),
    Symbol(String),
    Str(String),
    Bytes(Vec<u8>),
    /// A named account, token or contract from the scenario.
    Address(String),
    Vec(Vec<Arg>),
    Map(Vec<(Arg, Arg)>),
    Void,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ArgError {
    #[error("`{0}` has no type; write it as type:value, for example u32:1 (types: {TYPES})")]
    MissingType(String),
    #[error("unknown argument type `{0}` (types: {TYPES})")]
    UnknownType(String),
    #[error("`{value}` is not a valid {ty}")]
    InvalidValue { ty: &'static str, value: String },
    #[error("`{0}` is not a valid symbol: use at most 32 of a-z, A-Z, 0-9 and _")]
    InvalidSymbol(String),
    #[error("invalid {ty}: {detail}")]
    InvalidCollection { ty: &'static str, detail: String },
    #[error("{ty} element {index}: {source}")]
    Element {
        ty: &'static str,
        index: usize,
        #[source]
        source: Box<ArgError>,
    },
    #[error("no account, token or contract named `{0}` in the scenario")]
    UnknownName(String),
}

const TYPES: &str =
    "u32, i32, u64, i64, u128, i128, u256, i256, bool, symbol, string, bytes, address, vec, map, void";

fn number<T: std::str::FromStr>(ty: &'static str, value: &str) -> Result<T, ArgError> {
    value
        .replace('_', "")
        .parse()
        .map_err(|_| ArgError::InvalidValue {
            ty,
            value: value.into(),
        })
}

/// Parses a non-negative 256-bit value from decimal or `0x` hex, with
/// underscores allowed, into big-endian bytes. `None` when it does not fit.
fn magnitude256(value: &str) -> Option<[u8; 32]> {
    let digits = value.replace('_', "");
    if let Some(hex) = digits.strip_prefix("0x") {
        // Hex digits only: slicing below by byte offset needs ASCII.
        if hex.is_empty() || hex.len() > 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let padded = format!("{hex:0>64}");
        let mut out = [0u8; 32];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&padded[2 * i..2 * i + 2], 16).ok()?;
        }
        return Some(out);
    }
    if digits.is_empty() {
        return None;
    }
    // Little-endian 64-bit limbs: multiply by ten and add each digit.
    let mut limbs = [0u64; 4];
    for c in digits.chars() {
        let mut carry = u128::from(c.to_digit(10)?);
        for limb in &mut limbs {
            let v = u128::from(*limb) * 10 + carry;
            *limb = v as u64;
            carry = v >> 64;
        }
        if carry != 0 {
            return None;
        }
    }
    let mut out = [0u8; 32];
    for (i, limb) in limbs.iter().rev().enumerate() {
        out[8 * i..8 * i + 8].copy_from_slice(&limb.to_be_bytes());
    }
    Some(out)
}

fn u256(value: &str) -> Result<[u8; 32], ArgError> {
    magnitude256(value).ok_or_else(|| ArgError::InvalidValue {
        ty: "u256",
        value: value.into(),
    })
}

/// Two's complement of a big-endian 256-bit value.
fn negate(bytes: [u8; 32]) -> [u8; 32] {
    let mut out = bytes.map(|b| !b);
    for b in out.iter_mut().rev() {
        let (v, overflow) = b.overflowing_add(1);
        *b = v;
        if !overflow {
            break;
        }
    }
    out
}

fn i256(value: &str) -> Result<[u8; 32], ArgError> {
    let invalid = || ArgError::InvalidValue {
        ty: "i256",
        value: value.into(),
    };
    let (negative, digits) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value),
    };
    let m = magnitude256(digits).ok_or_else(invalid)?;
    // The top bit set means at least 2^255: only -2^255 itself fits.
    let min = {
        let mut b = [0u8; 32];
        b[0] = 0x80;
        b
    };
    if m[0] & 0x80 != 0 && !(negative && m == min) {
        return Err(invalid());
    }
    Ok(if negative { negate(m) } else { m })
}

pub fn is_symbol(s: &str) -> bool {
    s.len() <= 32 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn hex(value: &str) -> Result<Vec<u8>, ArgError> {
    let digits = value.strip_prefix("0x").unwrap_or(value);
    let invalid = || ArgError::InvalidValue {
        ty: "bytes",
        value: value.into(),
    };
    if !digits.len().is_multiple_of(2) {
        return Err(invalid());
    }
    (0..digits.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&digits[i..i + 2], 16).map_err(|_| invalid()))
        .collect()
}

fn unquote_string(value: &str) -> Result<String, ArgError> {
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        let inner = &value[1..value.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => {
                        return Err(ArgError::InvalidValue {
                            ty: "string",
                            value: value.into(),
                        });
                    }
                }
            } else {
                out.push(c);
            }
        }
        Ok(out)
    } else {
        Ok(value.into())
    }
}

fn split_top_level<'a>(ty: &'static str, inner: &'a str) -> Result<Vec<&'a str>, ArgError> {
    let trimmed = inner.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut depth_sq = 0usize;
    let mut depth_brace = 0usize;
    let mut in_quotes = false;
    let mut escape = false;

    for (i, ch) in inner.char_indices() {
        if in_quotes {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_quotes = false;
            }
            continue;
        }
        match ch {
            '"' => in_quotes = true,
            '[' => depth_sq += 1,
            ']' => {
                if depth_sq == 0 {
                    return Err(ArgError::InvalidCollection {
                        ty,
                        detail: "unexpected `]`".into(),
                    });
                }
                depth_sq -= 1;
            }
            '{' => depth_brace += 1,
            '}' => {
                if depth_brace == 0 {
                    return Err(ArgError::InvalidCollection {
                        ty,
                        detail: "unexpected `}`".into(),
                    });
                }
                depth_brace -= 1;
            }
            ',' if depth_sq == 0 && depth_brace == 0 => {
                parts.push(inner[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    if in_quotes {
        return Err(ArgError::InvalidCollection {
            ty,
            detail: "unterminated quoted string".into(),
        });
    }
    if depth_sq != 0 || depth_brace != 0 {
        return Err(ArgError::InvalidCollection {
            ty,
            detail: "unbalanced brackets".into(),
        });
    }
    parts.push(inner[start..].trim());
    Ok(parts)
}

fn split_map_entry(entry: &str) -> Option<(&str, &str)> {
    let bytes = entry.as_bytes();
    let mut depth_sq = 0usize;
    let mut depth_brace = 0usize;
    let mut in_quotes = false;
    let mut escape = false;
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if in_quotes {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_quotes = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => in_quotes = true,
            b'[' => depth_sq += 1,
            b']' => depth_sq = depth_sq.saturating_sub(1),
            b'{' => depth_brace += 1,
            b'}' => depth_brace = depth_brace.saturating_sub(1),
            b'=' if depth_sq == 0
                && depth_brace == 0
                && i + 1 < bytes.len()
                && bytes[i + 1] == b'>' =>
            {
                return Some((entry[..i].trim(), entry[i + 2..].trim()));
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn parse_vec(value: &str) -> Result<Vec<Arg>, ArgError> {
    let trimmed = value.trim();
    let inner = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(|| ArgError::InvalidCollection {
            ty: "vec",
            detail: format!("expected `[...]` in `{value}`"),
        })?;
    let parts = split_top_level("vec", inner)?;
    let mut out = Vec::with_capacity(parts.len());
    for (index, part) in parts.into_iter().enumerate() {
        if part.is_empty() {
            return Err(ArgError::InvalidCollection {
                ty: "vec",
                detail: format!("empty element at index {index}"),
            });
        }
        let arg = parse_arg(part).map_err(|source| ArgError::Element {
            ty: "vec",
            index,
            source: Box::new(source),
        })?;
        out.push(arg);
    }
    Ok(out)
}

fn parse_map(value: &str) -> Result<Vec<(Arg, Arg)>, ArgError> {
    let trimmed = value.trim();
    let inner = trimmed
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .ok_or_else(|| ArgError::InvalidCollection {
            ty: "map",
            detail: format!("expected `{{...}}` in `{value}`"),
        })?;
    let parts = split_top_level("map", inner)?;
    let mut out = Vec::with_capacity(parts.len());
    for (index, part) in parts.into_iter().enumerate() {
        let Some((k, v)) = split_map_entry(part) else {
            return Err(ArgError::InvalidCollection {
                ty: "map",
                detail: format!("entry {index} (`{part}`) must use `key => value`"),
            });
        };
        let key = parse_arg(k).map_err(|source| ArgError::Element {
            ty: "map key",
            index,
            source: Box::new(source),
        })?;
        let val = parse_arg(v).map_err(|source| ArgError::Element {
            ty: "map value",
            index,
            source: Box::new(source),
        })?;
        out.push((key, val));
    }
    Ok(out)
}

/// Parses one argument. `@name` is shorthand for `address:@name`.
pub fn parse_arg(text: &str) -> Result<Arg, ArgError> {
    let text = text.trim();
    if let Some(name) = text.strip_prefix('@') {
        return Ok(Arg::Address(name.into()));
    }
    if text == "void" {
        return Ok(Arg::Void);
    }
    let (ty, value) = text
        .split_once(':')
        .ok_or_else(|| ArgError::MissingType(text.into()))?;
    Ok(match ty {
        "u32" => Arg::U32(number("u32", value)?),
        "i32" => Arg::I32(number("i32", value)?),
        "u64" => Arg::U64(number("u64", value)?),
        "i64" => Arg::I64(number("i64", value)?),
        "u128" => Arg::U128(number("u128", value)?),
        "i128" => Arg::I128(number("i128", value)?),
        "u256" => Arg::U256(u256(value)?),
        "i256" => Arg::I256(i256(value)?),
        "bool" => match value {
            "true" => Arg::Bool(true),
            "false" => Arg::Bool(false),
            _ => {
                return Err(ArgError::InvalidValue {
                    ty: "bool",
                    value: value.into(),
                })
            }
        },
        "symbol" if is_symbol(value) => Arg::Symbol(value.into()),
        "symbol" => return Err(ArgError::InvalidSymbol(value.into())),
        "string" => Arg::Str(unquote_string(value)?),
        "bytes" => Arg::Bytes(hex(value)?),
        "address" => Arg::Address(value.strip_prefix('@').unwrap_or(value).into()),
        "vec" => Arg::Vec(parse_vec(value)?),
        "map" => Arg::Map(parse_map(value)?),
        other => return Err(ArgError::UnknownType(other.into())),
    })
}

impl Arg {
    /// The names this argument refers to, so a scenario can be checked
    /// before anything runs.
    pub fn name(&self) -> Option<&str> {
        match self {
            Arg::Address(name) => Some(name),
            _ => None,
        }
    }

    /// All scenario names referenced by this argument, including inside nested
    /// vectors and maps.
    pub fn names(&self) -> Vec<&str> {
        let mut out = Vec::new();
        self.collect_names(&mut out);
        out
    }

    fn collect_names<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Arg::Address(name) => out.push(name.as_str()),
            Arg::Vec(items) => {
                for item in items {
                    item.collect_names(out);
                }
            }
            Arg::Map(entries) => {
                for (k, v) in entries {
                    k.collect_names(out);
                    v.collect_names(out);
                }
            }
            _ => {}
        }
    }

    pub fn to_val(&self, env: &Env, names: &HashMap<String, Address>) -> Result<Val, ArgError> {
        Ok(match self {
            Arg::U32(v) => v.into_val(env),
            Arg::I32(v) => v.into_val(env),
            Arg::U64(v) => v.into_val(env),
            Arg::I64(v) => v.into_val(env),
            Arg::U128(v) => v.into_val(env),
            Arg::I128(v) => v.into_val(env),
            Arg::U256(b) => U256::from_be_bytes(env, &Bytes::from_array(env, b)).into_val(env),
            Arg::I256(b) => I256::from_be_bytes(env, &Bytes::from_array(env, b)).into_val(env),
            Arg::Bool(v) => v.into_val(env),
            Arg::Symbol(s) => Symbol::new(env, s).into_val(env),
            Arg::Str(s) => SorobanString::from_str(env, s).into_val(env),
            Arg::Bytes(b) => Bytes::from_slice(env, b).into_val(env),
            Arg::Address(name) => names
                .get(name)
                .ok_or_else(|| ArgError::UnknownName(name.clone()))?
                .into_val(env),
            Arg::Vec(items) => {
                let mut out = SorobanVec::new(env);
                for item in items {
                    out.push_back(item.to_val(env, names)?);
                }
                out.into_val(env)
            }
            Arg::Map(entries) => {
                let mut out = SorobanMap::new(env);
                for (k, v) in entries {
                    out.set(k.to_val(env, names)?, v.to_val(env, names)?);
                }
                out.into_val(env)
            }
            Arg::Void => ().into_val(env),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::{
        testutils::{Address as _, EnvTestConfig},
        TryFromVal,
    };

    #[test]
    fn parses_every_type() {
        assert_eq!(parse_arg("u32:7"), Ok(Arg::U32(7)));
        assert_eq!(parse_arg("i32:-7"), Ok(Arg::I32(-7)));
        assert_eq!(parse_arg("u64:1_000"), Ok(Arg::U64(1_000)));
        assert_eq!(parse_arg("i64:-1"), Ok(Arg::I64(-1)));
        assert_eq!(parse_arg("u128:5"), Ok(Arg::U128(5)));
        assert_eq!(parse_arg("i128:10_000_000"), Ok(Arg::I128(10_000_000)));
        assert_eq!(parse_arg("bool:true"), Ok(Arg::Bool(true)));
        assert_eq!(
            parse_arg("symbol:hello_1"),
            Ok(Arg::Symbol("hello_1".into()))
        );
        assert_eq!(parse_arg("string:a b:c"), Ok(Arg::Str("a b:c".into())));
        assert_eq!(parse_arg("bytes:0xdead"), Ok(Arg::Bytes(vec![0xde, 0xad])));
        assert_eq!(
            parse_arg("address:@alice"),
            Ok(Arg::Address("alice".into()))
        );
        assert_eq!(parse_arg("@alice"), Ok(Arg::Address("alice".into())));
        assert_eq!(parse_arg("void"), Ok(Arg::Void));
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!(parse_arg("7"), Err(ArgError::MissingType("7".into())));
        assert_eq!(parse_arg("f64:1"), Err(ArgError::UnknownType("f64".into())));
        assert!(matches!(
            parse_arg("u32:-1"),
            Err(ArgError::InvalidValue { .. })
        ));
        assert!(matches!(
            parse_arg("bool:yes"),
            Err(ArgError::InvalidValue { .. })
        ));
        assert!(matches!(
            parse_arg("bytes:abc"),
            Err(ArgError::InvalidValue { .. })
        ));
        assert_eq!(
            parse_arg("symbol:has space"),
            Err(ArgError::InvalidSymbol("has space".into()))
        );
        assert!(matches!(
            parse_arg(&format!("symbol:{}", "a".repeat(33))),
            Err(ArgError::InvalidSymbol(_))
        ));
    }

    #[test]
    fn parses_256_bit_integers() {
        let one = {
            let mut b = [0u8; 32];
            b[31] = 1;
            b
        };
        assert_eq!(parse_arg("u256:1"), Ok(Arg::U256(one)));
        assert_eq!(parse_arg("u256:0x01"), Ok(Arg::U256(one)));
        assert_eq!(parse_arg("i256:-1"), Ok(Arg::I256([0xff; 32])));

        let u256_max =
            "115792089237316195423570985008687907853269984665640564039457584007913129639935";
        assert_eq!(
            parse_arg(&format!("u256:{u256_max}")),
            Ok(Arg::U256([0xff; 32]))
        );
        assert_eq!(
            parse_arg(&format!("u256:0x{}", "f".repeat(64))),
            Ok(Arg::U256([0xff; 32]))
        );

        let i256_max =
            "57896044618658097711785492504343953926634992332820282019728792003956564819967";
        let i256_min =
            "-57896044618658097711785492504343953926634992332820282019728792003956564819968";
        let mut max = [0xff; 32];
        max[0] = 0x7f;
        let mut min = [0u8; 32];
        min[0] = 0x80;
        assert_eq!(parse_arg(&format!("i256:{i256_max}")), Ok(Arg::I256(max)));
        assert_eq!(parse_arg(&format!("i256:{i256_min}")), Ok(Arg::I256(min)));
    }

    #[test]
    fn rejects_out_of_range_256_bit_integers() {
        let too_big =
            "115792089237316195423570985008687907853269984665640564039457584007913129639936";
        for text in [
            format!("u256:{too_big}"),
            format!("u256:0x1{}", "0".repeat(64)),
            "u256:-1".to_string(),
            "u256:".to_string(),
            "u256:12a".to_string(),
            "u256:0xé".to_string(),
            "u256:0xg1".to_string(),
            "i256:57896044618658097711785492504343953926634992332820282019728792003956564819968"
                .to_string(),
            "i256:-57896044618658097711785492504343953926634992332820282019728792003956564819969"
                .to_string(),
        ] {
            assert!(
                matches!(parse_arg(&text), Err(ArgError::InvalidValue { .. })),
                "{text}"
            );
        }
    }

    #[test]
    fn converts_to_host_values() {
        let env = Env::new_with_config(EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        let alice = Address::generate(&env);
        let names = HashMap::from([("alice".to_string(), alice.clone())]);

        let v = Arg::I128(42).to_val(&env, &names).unwrap();
        assert_eq!(i128::try_from_val(&env, &v).unwrap(), 42);
        let v = parse_arg("u256:0x0100000000000000000000000000000000")
            .unwrap()
            .to_val(&env, &names)
            .unwrap();
        assert_eq!(
            U256::try_from_val(&env, &v).unwrap(),
            U256::from_parts(&env, 0, 1, 0, 0)
        );
        let v = parse_arg("i256:-1").unwrap().to_val(&env, &names).unwrap();
        assert_eq!(
            I256::try_from_val(&env, &v).unwrap(),
            I256::from_i128(&env, -1)
        );
        let v = Arg::Address("alice".into()).to_val(&env, &names).unwrap();
        assert_eq!(Address::try_from_val(&env, &v).unwrap(), alice);
        assert!(matches!(
            Arg::Address("bob".into()).to_val(&env, &names),
            Err(ArgError::UnknownName(name)) if name == "bob"
        ));
    }

    #[test]
    fn parses_nested_vectors_and_maps_with_quoted_strings() {
        assert_eq!(parse_arg("vec:[]"), Ok(Arg::Vec(vec![])));
        assert_eq!(parse_arg("map:{}"), Ok(Arg::Map(vec![])));
        assert_eq!(
            parse_arg(r#"vec:[u32:1, string:"a, b", vec:[symbol:ok, @alice]]"#),
            Ok(Arg::Vec(vec![
                Arg::U32(1),
                Arg::Str("a, b".into()),
                Arg::Vec(vec![Arg::Symbol("ok".into()), Arg::Address("alice".into())]),
            ]))
        );
        assert_eq!(
            parse_arg(r#"map:{symbol:a => u32:10, string:"k => 1" => vec:[@alice, bool:true]}"#),
            Ok(Arg::Map(vec![
                (Arg::Symbol("a".into()), Arg::U32(10)),
                (
                    Arg::Str("k => 1".into()),
                    Arg::Vec(vec![Arg::Address("alice".into()), Arg::Bool(true)]),
                ),
            ]))
        );
        let parsed = parse_arg("map:{@alice => vec:[@bob]}").unwrap();
        assert_eq!(parsed.names(), vec!["alice", "bob"]);
    }

    #[test]
    fn rejects_invalid_collections_with_element_context() {
        let err = parse_arg("vec:[u32:1, u32:nope]").unwrap_err().to_string();
        assert!(err.contains("vec element 1"), "{err}");
        assert!(err.contains("`nope` is not a valid u32"), "{err}");

        let err = parse_arg("map:{symbol:a => u32:1, bad_entry}")
            .unwrap_err()
            .to_string();
        assert!(err.contains("entry 1"), "{err}");
        assert!(err.contains("key => value"), "{err}");

        let err = parse_arg("map:{symbol:a => bool:maybe}")
            .unwrap_err()
            .to_string();
        assert!(err.contains("map value element 0"), "{err}");
    }

    #[test]
    fn converts_vec_and_map_to_host_values() {
        let env = Env::new_with_config(EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        let alice = Address::generate(&env);
        let names = HashMap::from([("alice".to_string(), alice.clone())]);

        let vec_val = parse_arg("vec:[u32:10, u32:20, u32:30]")
            .unwrap()
            .to_val(&env, &names)
            .unwrap();
        let host_vec = SorobanVec::<u32>::try_from_val(&env, &vec_val).unwrap();
        assert_eq!(host_vec.len(), 3);
        assert_eq!(host_vec.get(0), Some(10));
        assert_eq!(host_vec.get(2), Some(30));

        let map_val = parse_arg("map:{symbol:owner => @alice}")
            .unwrap()
            .to_val(&env, &names)
            .unwrap();
        let host_map = SorobanMap::<Symbol, Address>::try_from_val(&env, &map_val).unwrap();
        assert_eq!(host_map.get(Symbol::new(&env, "owner")), Some(alice));
    }
}
