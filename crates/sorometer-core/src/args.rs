//! Call arguments written as `type:value` strings, for example `u32:1`,
//! `i128:1_000_000`, `symbol:hello` or `@alice`.

use std::collections::HashMap;

use soroban_sdk::{
    Address, Bytes, BytesN, Env, IntoVal, String as SorobanString, Symbol, Val, I256, U256,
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
    /// Fixed-length byte array (`BytesN<N>`), where `N` is inferred from the hex length.
    BytesN(Vec<u8>),
    /// A named account, token or contract from the scenario.
    Address(String),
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
    #[error("unsupported bytesn length {0} (supported lengths: 1, 2, 4, 8, 16, 20, 32, 33, 48, 64, 65, 96, 128)")]
    UnsupportedBytesNLength(usize),
    #[error("no account, token or contract named `{0}` in the scenario")]
    UnknownName(String),
}

const TYPES: &str =
    "u32, i32, u64, i64, u128, i128, u256, i256, bool, symbol, string, bytes, bytesn, address, void";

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

const SUPPORTED_BYTESN_LENGTHS: &[usize] = &[1, 2, 4, 8, 16, 20, 32, 33, 48, 64, 65, 96, 128];

fn hex(ty: &'static str, value: &str) -> Result<Vec<u8>, ArgError> {
    let digits = value.strip_prefix("0x").unwrap_or(value);
    let invalid = || ArgError::InvalidValue {
        ty,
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

fn bytesn(value: &str) -> Result<Vec<u8>, ArgError> {
    let bytes = hex("bytesn", value)?;
    if !SUPPORTED_BYTESN_LENGTHS.contains(&bytes.len()) {
        return Err(ArgError::UnsupportedBytesNLength(bytes.len()));
    }
    Ok(bytes)
}

fn bytesn_to_val(env: &Env, bytes: &[u8]) -> Result<Val, ArgError> {
    macro_rules! convert_len {
        ($($n:literal),+ $(,)?) => {
            match bytes.len() {
                $(
                    $n => {
                        let arr: [u8; $n] = bytes
                            .try_into()
                            .map_err(|_| ArgError::UnsupportedBytesNLength(bytes.len()))?;
                        Ok(BytesN::<$n>::from_array(env, &arr).into_val(env))
                    }
                )+
                n => Err(ArgError::UnsupportedBytesNLength(n)),
            }
        };
    }
    convert_len!(1, 2, 4, 8, 16, 20, 32, 33, 48, 64, 65, 96, 128)
}

/// Parses one argument. `@name` is shorthand for `address:@name`.
pub fn parse_arg(text: &str) -> Result<Arg, ArgError> {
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
        "string" => Arg::Str(value.into()),
        "bytes" => Arg::Bytes(hex("bytes", value)?),
        "bytesn" => Arg::BytesN(bytesn(value)?),
        "address" => Arg::Address(value.strip_prefix('@').unwrap_or(value).into()),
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
            Arg::BytesN(b) => bytesn_to_val(env, b)?,
            Arg::Address(name) => names
                .get(name)
                .ok_or_else(|| ArgError::UnknownName(name.clone()))?
                .into_val(env),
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

    #[soroban_sdk::contract]
    struct BytesNContract;

    #[soroban_sdk::contractimpl]
    impl BytesNContract {
        pub fn first_byte(hash: BytesN<32>) -> u32 {
            u32::from(hash.get(0).unwrap_or(0))
        }
    }

    #[test]
    fn parses_and_invokes_bytesn_32() {
        let hex32 = format!("0xab{}", "00".repeat(31));
        let parsed = parse_arg(&format!("bytesn:{hex32}")).unwrap();
        assert_eq!(
            parsed,
            Arg::BytesN({
                let mut v = vec![0u8; 32];
                v[0] = 0xab;
                v
            })
        );

        assert_eq!(
            parse_arg("bytesn:0x010203"),
            Err(ArgError::UnsupportedBytesNLength(3))
        );
        assert!(matches!(
            parse_arg("bytesn:0xzz"),
            Err(ArgError::InvalidValue { ty: "bytesn", .. })
        ));

        let env = Env::new_with_config(EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        let names = HashMap::new();
        let val = parsed.to_val(&env, &names).unwrap();
        let decoded = BytesN::<32>::try_from_val(&env, &val).unwrap();
        assert_eq!(decoded.get(0), Some(0xab));

        // End-to-end contract call taking BytesN<32>.
        let contract_id = env.register(BytesNContract, ());
        let mut invoke_args = soroban_sdk::Vec::new(&env);
        invoke_args.push_back(val);
        let res: Val =
            env.invoke_contract(&contract_id, &Symbol::new(&env, "first_byte"), invoke_args);
        assert_eq!(u32::try_from_val(&env, &res).unwrap(), 0xab);
    }
}
