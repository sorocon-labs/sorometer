use std::collections::BTreeMap;

use serde::Deserialize;
use thiserror::Error;

use crate::model::{Metric, Outcome, Report, METRICS};

// === Types

/// Absolute caps per call, read from a budget file:
///
/// ```toml
/// [calls.increment]
/// instructions = 2_000_000
/// fee = 50_000
/// ```
///
/// A `*` in a name matches any run of characters, as in `[calls."swap_*"]`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    #[serde(default)]
    pub calls: BTreeMap<String, CallBudget>,
}

/// Metric name to cap. Names are those of `Metric::name`.
pub type CallBudget = BTreeMap<String, i64>;

#[derive(Deserialize)]
#[cfg_attr(
    feature = "schema",
    derive(schemars::JsonSchema),
    schemars(rename = "Budget", description = "Caps for the calls of a scenario.")
)]
#[serde(deny_unknown_fields)]
struct RawBudget {
    /// Caps by call name. A `*` in a name matches any run of characters.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(schema_with = "schema::calls"))]
    calls: BTreeMap<String, BTreeMap<String, RawCap>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawCap {
    Int(i64),
    Str(String),
}

#[derive(Debug, Error)]
pub enum BudgetError {
    #[error("budget file: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("budget for `{call}` names unknown metric `{metric}` (known: {known})")]
    UnknownMetric {
        call: String,
        metric: String,
        known: String,
    },
    #[error("budget for `{call}`.{metric}: invalid cap `{raw}` ({reason})")]
    InvalidCap {
        call: String,
        metric: String,
        raw: String,
        reason: String,
    },
}

/// The JSON Schema of a budget file. It is written from `METRICS`, because the
/// types above do not say which metrics exist and which units each one takes.
#[cfg(feature = "schema")]
mod schema {
    use std::borrow::Cow;

    use schemars::{json_schema, JsonSchema, Schema, SchemaGenerator};

    use super::{is_byte_metric, Budget, RawBudget};
    use crate::model::{Metric, METRICS};

    impl JsonSchema for Budget {
        fn schema_name() -> Cow<'static, str> {
            RawBudget::schema_name()
        }

        fn json_schema(generator: &mut SchemaGenerator) -> Schema {
            RawBudget::json_schema(generator)
        }
    }

    pub fn calls(_: &mut SchemaGenerator) -> Schema {
        let mut caps = schemars::Schema::default();
        for metric in METRICS {
            caps.ensure_object()
                .insert(metric.name().into(), cap(metric).into());
        }
        json_schema!({
            "type": "object",
            "additionalProperties": {
                "type": "object",
                "properties": caps,
                "additionalProperties": false
            }
        })
    }

    fn cap(metric: Metric) -> Schema {
        const INTEGER: &str = "[0-9]+(_[0-9]+)*";
        let (units, hint) = if is_byte_metric(metric) {
            (
                Some("B|KB|KiB|MB|MiB"),
                "bytes, or a string such as \"64 KiB\"",
            )
        } else if metric == Metric::Fee {
            (
                Some("stroops|XLM"),
                "stroops, or a string such as \"0.5 XLM\"",
            )
        } else {
            (None, "an integer, or a string such as \"2_000_000\"")
        };
        let with_unit = units.map_or(String::new(), |units| {
            format!(r"|{INTEGER}(\.{INTEGER})?\s*({units})")
        });
        json_schema!({
            "description": format!("Cap: {hint}."),
            "anyOf": [
                { "type": "integer", "format": "int64" },
                { "type": "string", "pattern": format!(r"^\s*({INTEGER}{with_unit})\s*$") }
            ]
        })
    }
}

fn is_byte_metric(metric: Metric) -> bool {
    matches!(
        metric,
        Metric::MemBytes | Metric::ReadBytes | Metric::WriteBytes | Metric::EventsBytes
    )
}

fn parse_scaled_decimal(number: &str, scale: i128) -> Result<i64, String> {
    let cleaned: String = number.chars().filter(|&c| c != '_').collect();
    if cleaned.is_empty() || cleaned.starts_with('-') || cleaned.starts_with('+') {
        return Err("expected a non-negative number".to_string());
    }
    if number.starts_with('_')
        || number.ends_with('_')
        || number.contains("__")
        || number.contains("._")
        || number.contains("_.")
    {
        return Err("misplaced underscore separator".to_string());
    }

    let mut parts = cleaned.split('.');
    let whole_str = parts.next().unwrap_or("");
    let frac_str = parts.next();
    if parts.next().is_some() {
        return Err("multiple decimal points".to_string());
    }
    if whole_str.is_empty() || !whole_str.chars().all(|c| c.is_ascii_digit()) {
        return Err("expected digits".to_string());
    }

    let whole: i128 = whole_str
        .parse()
        .map_err(|_| "number is too large".to_string())?;
    let mut total = whole
        .checked_mul(scale)
        .ok_or_else(|| "cap overflows i64".to_string())?;

    if let Some(frac) = frac_str {
        if frac.is_empty() || !frac.chars().all(|c| c.is_ascii_digit()) {
            return Err("expected digits after decimal point".to_string());
        }
        let frac_trimmed = frac.trim_end_matches('0');
        if !frac_trimmed.is_empty() {
            let digits = u32::try_from(frac_trimmed.len())
                .map_err(|_| "too many fractional digits".to_string())?;
            let denom = 10_i128
                .checked_pow(digits)
                .ok_or_else(|| "too many fractional digits".to_string())?;
            let frac_val: i128 = frac_trimmed
                .parse()
                .map_err(|_| "fractional part is too large".to_string())?;
            let numerator = frac_val
                .checked_mul(scale)
                .ok_or_else(|| "cap overflows i64".to_string())?;
            if numerator % denom != 0 {
                return Err("fractional value is not a whole number of base units".to_string());
            }
            total = total
                .checked_add(numerator / denom)
                .ok_or_else(|| "cap overflows i64".to_string())?;
        }
    }

    i64::try_from(total).map_err(|_| "cap overflows i64".to_string())
}

fn parse_cap_str(
    call: &str,
    metric_name: &str,
    metric: Metric,
    raw: &str,
) -> Result<i64, BudgetError> {
    let trimmed = raw.trim();
    let invalid = |reason: String| BudgetError::InvalidCap {
        call: call.to_string(),
        metric: metric_name.to_string(),
        raw: raw.to_string(),
        reason,
    };
    if trimmed.is_empty() {
        return Err(invalid("empty cap".to_string()));
    }

    let num_end = trimmed
        .find(|c: char| !c.is_ascii_digit() && c != '_' && c != '.')
        .unwrap_or(trimmed.len());
    let (num_part, unit_part) = trimmed.split_at(num_end);
    let unit = unit_part.trim();

    if num_part.is_empty() {
        return Err(invalid("missing number".to_string()));
    }

    let scale: i128 = if unit.is_empty() {
        if num_part.contains('.') {
            return Err(invalid("unitless cap must be an integer".to_string()));
        }
        1
    } else if is_byte_metric(metric) {
        match unit {
            "B" => 1,
            "KB" => 1_000,
            "KiB" => 1_024,
            "MB" => 1_000_000,
            "MiB" => 1_048_576,
            _ => {
                return Err(invalid(format!(
                    "unit `{unit}` is not valid for byte metric `{metric_name}` (expected B, KB, KiB, MB or MiB)"
                )));
            }
        }
    } else if metric == Metric::Fee {
        match unit {
            "stroops" => 1,
            "XLM" => 10_000_000,
            _ => {
                return Err(invalid(format!(
                    "unit `{unit}` is not valid for `fee` (expected stroops or XLM)"
                )));
            }
        }
    } else {
        return Err(invalid(format!(
            "unit `{unit}` is not valid for `{metric_name}` (expected a plain integer, optionally with `_` separators)"
        )));
    };

    parse_scaled_decimal(num_part, scale).map_err(invalid)
}

impl Budget {
    pub fn parse(text: &str) -> Result<Budget, BudgetError> {
        let raw: RawBudget = toml::from_str(text)?;
        let mut calls = BTreeMap::new();
        for (call, raw_caps) in raw.calls {
            let mut caps = BTreeMap::new();
            for (metric_name, raw_cap) in raw_caps {
                let Some(metric) = Metric::from_name(&metric_name) else {
                    return Err(BudgetError::UnknownMetric {
                        call,
                        metric: metric_name,
                        known: METRICS.map(Metric::name).join(", "),
                    });
                };
                let value = match raw_cap {
                    RawCap::Int(v) => v,
                    RawCap::Str(s) => parse_cap_str(&call, &metric_name, metric, &s)?,
                };
                caps.insert(metric_name, value);
            }
            calls.insert(call, caps);
        }
        Ok(Budget { calls })
    }

    /// The caps for a call: its exact table if there is one, otherwise the
    /// matching pattern with the most literal text (`"*"` has none, so it comes
    /// last). `Err` holds two patterns that match equally well.
    fn caps_for(&self, call: &str) -> Result<Option<&CallBudget>, (&str, &str)> {
        if let Some(caps) = self.calls.get(call) {
            return Ok(Some(caps));
        }
        let mut matching: Vec<_> = self
            .calls
            .iter()
            .filter(|(pattern, _)| matches_pattern(pattern, call))
            .map(|(pattern, caps)| (literal_len(pattern), pattern.as_str(), caps))
            .collect();
        // Stable, so equally specific patterns stay in name order.
        matching.sort_by_key(|(len, ..)| std::cmp::Reverse(*len));
        match matching[..] {
            [(a_len, a, _), (b_len, b, _), ..] if a_len == b_len => Err((a, b)),
            [(.., caps), ..] => Ok(Some(caps)),
            [] => Ok(None),
        }
    }
}

/// Characters in a pattern that are not `*`: the more, the more specific.
fn literal_len(pattern: &str) -> usize {
    pattern.chars().filter(|c| *c != '*').count()
}

/// Whether `name` matches `pattern`, where each `*` stands for any run of
/// characters, including none.
fn matches_pattern(pattern: &str, name: &str) -> bool {
    let Some((prefix, rest)) = pattern.split_once('*') else {
        return pattern == name;
    };
    let Some(mut name) = name.strip_prefix(prefix) else {
        return false;
    };
    let (middle, suffix) = rest.rsplit_once('*').unwrap_or(("", rest));
    // Taking the first match of each part leaves the most text for the others.
    for part in middle.split('*') {
        let Some(at) = name.find(part) else {
            return false;
        };
        name = &name[at + part.len()..];
    }
    name.ends_with(suffix)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindingKind {
    Warning,
    Failure,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub kind: FindingKind,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct CheckOptions<'a> {
    pub budget: Option<&'a Budget>,
    pub baseline: Option<&'a Report>,
    /// Allowed growth over the baseline, in percent.
    pub tolerance_pct: u32,
    /// Warn when a call uses at least this share of a network limit, in percent.
    pub warn_at_pct: u32,
    /// Fail calls that error instead of only reporting them.
    pub fail_on_error: bool,
    /// Warn when a measured value is below its budget cap by more than this share, in percent.
    pub max_headroom_pct: Option<u32>,
}

impl Default for CheckOptions<'_> {
    fn default() -> Self {
        CheckOptions {
            budget: None,
            baseline: None,
            tolerance_pct: 5,
            warn_at_pct: 80,
            fail_on_error: true,
            max_headroom_pct: None,
        }
    }
}

// === Checks

fn finding(kind: FindingKind, message: String) -> Finding {
    Finding { kind, message }
}

/// Checks a report against network limits, an optional budget and an
/// optional baseline. Failures make `sorometer` exit non-zero.
pub fn check(report: &Report, options: &CheckOptions) -> Vec<Finding> {
    let mut out = Vec::new();
    for m in &report.measurements {
        if let Outcome::Error { message } = &m.outcome {
            let kind = if options.fail_on_error {
                FindingKind::Failure
            } else {
                FindingKind::Warning
            };
            out.push(finding(kind, format!("`{}` failed: {message}", m.name)));
            continue;
        }
        for metric in METRICS {
            let value = metric.value(m);
            if let Some(limit) = metric.limit(&report.limits).filter(|l| *l > 0) {
                if value > limit {
                    out.push(finding(
                        FindingKind::Failure,
                        format!(
                            "`{}` uses {value} {}, over the network limit of {limit}",
                            m.name,
                            metric.name()
                        ),
                    ));
                } else if value * 100 >= limit * options.warn_at_pct as i64 {
                    out.push(finding(
                        FindingKind::Warning,
                        format!(
                            "`{}` uses {}% of the {} limit",
                            m.name,
                            value * 100 / limit,
                            metric.name()
                        ),
                    ));
                }
            }
        }
    }
    if let Some(budget) = options.budget {
        for m in &report.measurements {
            let caps = match budget.caps_for(&m.name) {
                Ok(Some(caps)) => caps,
                Ok(None) => continue,
                Err((a, b)) => {
                    out.push(finding(
                        FindingKind::Failure,
                        format!(
                            "`{}` matches budget patterns `{a}` and `{b}` equally well; add a table for the call or make one pattern more specific",
                            m.name
                        ),
                    ));
                    continue;
                }
            };
            if m.outcome != Outcome::Ok {
                continue;
            }
            for (name, cap) in caps {
                let metric = Metric::from_name(name).expect("validated by Budget::parse");
                let value = metric.value(m);
                if value > *cap {
                    out.push(finding(
                        FindingKind::Failure,
                        format!("`{}` {name} is {value}, over its budget of {cap}", m.name),
                    ));
                } else if let Some(max_headroom) = options.max_headroom_pct {
                    if *cap > 0 {
                        let headroom = i128::from(*cap) - i128::from(value);
                        if headroom * 100 > i128::from(*cap) * i128::from(max_headroom) {
                            let headroom_pct = headroom * 100 / i128::from(*cap);
                            out.push(finding(
                                FindingKind::Warning,
                                format!(
                                    "`{}` {name} is {value}, {headroom_pct}% below its budget of {cap} (max headroom {max_headroom}%)",
                                    m.name
                                ),
                            ));
                        }
                    }
                }
            }
        }
        for call in budget.calls.keys().filter(|call| call.as_str() != "*") {
            if report
                .measurements
                .iter()
                .any(|m| matches_pattern(call, &m.name))
            {
                continue;
            }
            let message = if call.contains('*') {
                format!("budget pattern `{call}` matches no call in the scenario")
            } else {
                format!("budget names `{call}`, which the scenario does not run")
            };
            out.push(finding(FindingKind::Warning, message));
        }
    }
    if let Some(baseline) = options.baseline {
        // Another SDK means another host, limits and fee rates, so a change
        // in the numbers may not come from the contract.
        if baseline.limits.source != report.limits.source {
            out.push(finding(
                FindingKind::Warning,
                format!(
                    "the baseline was measured with {}, this run with {}; numbers can change with the SDK alone",
                    baseline.limits.source, report.limits.source
                ),
            ));
        }
        // A renamed call would otherwise drop out of regression checking
        // without anyone noticing.
        for before in &baseline.measurements {
            if report.get(&before.name).is_none() {
                out.push(finding(
                    FindingKind::Warning,
                    format!("`{}` is in the baseline but was not run", before.name),
                ));
            }
        }
        for m in &report.measurements {
            let Some(before) = baseline.get(&m.name) else {
                out.push(finding(
                    FindingKind::Warning,
                    format!(
                        "`{}` is new: the baseline has nothing to compare it with",
                        m.name
                    ),
                ));
                continue;
            };
            if m.outcome != Outcome::Ok || before.outcome != Outcome::Ok {
                continue;
            }
            if let (Some(old_hash), Some(new_hash)) = (&before.inputs_hash, &m.inputs_hash) {
                if old_hash != new_hash {
                    out.push(finding(
                        FindingKind::Warning,
                        format!(
                            "`{}` inputs changed since the baseline ({old_hash} -> {new_hash}); skipping regression check",
                            m.name
                        ),
                    ));
                    continue;
                }
            }
            for metric in METRICS {
                let (old, new) = (metric.value(before), metric.value(m));
                if new > old
                    && (i128::from(new) - i128::from(old)) * 100
                        > i128::from(old) * i128::from(options.tolerance_pct)
                {
                    let pct = if old == 0 {
                        "new".to_string()
                    } else {
                        format!(
                            "+{}%",
                            (i128::from(new) - i128::from(old)) * 100 / i128::from(old)
                        )
                    };
                    out.push(finding(
                        FindingKind::Failure,
                        format!(
                            "`{}` {} went from {old} to {new} ({pct}), over the {}% tolerance",
                            m.name,
                            metric.name(),
                            options.tolerance_pct
                        ),
                    ));
                } else if old > 0
                    && new < old
                    && (i128::from(old) - i128::from(new)) * 100
                        > i128::from(old) * i128::from(options.tolerance_pct) * 2
                {
                    out.push(finding(
                        FindingKind::Warning,
                        format!(
                            "`{}` {} dropped from {old} to {new}, more than twice the {}% tolerance; consider refreshing the baseline",
                            m.name,
                            metric.name(),
                            options.tolerance_pct
                        ),
                    ));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::*;

    fn failures(f: &[Finding]) -> usize {
        f.iter().filter(|f| f.kind == FindingKind::Failure).count()
    }

    #[test]
    fn clean_report_has_no_findings() {
        let r = report(vec![measurement("a", 1_000_000, 100)]);
        assert!(check(&r, &CheckOptions::default()).is_empty());
    }

    #[test]
    fn over_the_network_limit_fails() {
        let r = report(vec![measurement("a", 500_000_000, 100)]);
        let f = check(&r, &CheckOptions::default());
        assert_eq!(failures(&f), 1);
        assert!(f[0].message.contains("over the network limit"), "{f:?}");
    }

    #[test]
    fn near_the_limit_warns() {
        let r = report(vec![measurement("a", 360_000_000, 100)]);
        let f = check(&r, &CheckOptions::default());
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].kind, FindingKind::Warning);
        assert!(f[0].message.contains("90%"), "{f:?}");
    }

    #[test]
    fn budget_caps_fail() {
        let budget = Budget::parse("[calls.a]\ninstructions = 1_000\nfee = 1_000\n").unwrap();
        let r = report(vec![measurement("a", 2_000, 10)]);
        let f = check(
            &r,
            &CheckOptions {
                budget: Some(&budget),
                ..Default::default()
            },
        );
        assert_eq!(failures(&f), 1);
        assert!(f[0].message.contains("over its budget of 1000"), "{f:?}");
    }

    #[test]
    fn wildcard_budget_applies_to_calls_without_named_budgets() {
        let budget = Budget::parse("[calls.\"*\"]\ninstructions = 1_000\n").unwrap();
        let r = report(vec![
            measurement("a", 2_000, 10),
            measurement("b", 3_000, 10),
        ]);
        let f = check(
            &r,
            &CheckOptions {
                budget: Some(&budget),
                ..Default::default()
            },
        );
        assert_eq!(failures(&f), 2, "{f:?}");
        assert!(f.iter().any(|finding| finding.message.starts_with("`a`")));
        assert!(f.iter().any(|finding| finding.message.starts_with("`b`")));
    }

    #[test]
    fn named_budget_replaces_wildcard_caps() {
        let budget = Budget::parse(
            "[calls.\"*\"]\ninstructions = 1_000\nfee = 1\n[calls.a]\ninstructions = 2_000\n",
        )
        .unwrap();
        let r = report(vec![
            measurement("a", 1_500, 10),
            measurement("b", 1_500, 10),
        ]);
        let f = check(
            &r,
            &CheckOptions {
                budget: Some(&budget),
                ..Default::default()
            },
        );
        assert_eq!(failures(&f), 2, "{f:?}");
        assert!(f.iter().all(|finding| finding.message.starts_with("`b`")));
        assert!(f
            .iter()
            .any(|finding| finding.message.contains("instructions")));
        assert!(f.iter().any(|finding| finding.message.contains("fee")));
    }

    #[test]
    fn budget_rejects_unknown_metrics() {
        let err = Budget::parse("[calls.a]\ngas = 1\n").unwrap_err();
        assert!(err.to_string().contains("unknown metric `gas`"), "{err}");
    }

    #[test]
    fn budget_for_a_missing_call_warns() {
        let budget = Budget::parse("[calls.gone]\nfee = 1\n").unwrap();
        let r = report(vec![measurement("a", 1, 1)]);
        let f = check(
            &r,
            &CheckOptions {
                budget: Some(&budget),
                ..Default::default()
            },
        );
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].kind, FindingKind::Warning);
    }

    #[test]
    fn growth_within_tolerance_passes_and_beyond_fails() {
        let base = report(vec![measurement("a", 1_000_000, 1_000)]);
        let within = report(vec![measurement("a", 1_040_000, 1_000)]);
        let beyond = report(vec![measurement("a", 1_100_000, 1_000)]);
        let opts = CheckOptions {
            baseline: Some(&base),
            ..Default::default()
        };
        assert!(check(&within, &opts).is_empty());
        let f = check(&beyond, &opts);
        assert_eq!(failures(&f), 1);
        assert!(f[0].message.contains("+10%"), "{f:?}");
    }

    #[test]
    fn added_and_removed_calls_warn() {
        let base = report(vec![
            measurement("old", 1_000, 10),
            measurement("kept", 1_000, 10),
        ]);
        let now = report(vec![
            measurement("kept", 1_000, 10),
            measurement("new", 1_000, 10),
        ]);
        let f = check(
            &now,
            &CheckOptions {
                baseline: Some(&base),
                ..Default::default()
            },
        );
        assert_eq!(f.len(), 2, "{f:?}");
        assert!(f.iter().all(|f| f.kind == FindingKind::Warning));
        assert!(f.iter().any(|f| f
            .message
            .contains("`old` is in the baseline but was not run")));
        assert!(f.iter().any(|f| f.message.contains("`new` is new")));
    }

    #[test]
    fn a_baseline_from_another_sdk_warns() {
        let mut base = report(vec![measurement("a", 1_000, 10)]);
        base.limits.source = "Stellar Mainnet snapshot in soroban-sdk 29.0.1".into();
        let now = report(vec![measurement("a", 1_000, 10)]);
        let f = check(
            &now,
            &CheckOptions {
                baseline: Some(&base),
                ..Default::default()
            },
        );
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].kind, FindingKind::Warning);
        assert!(f[0].message.contains("soroban-sdk 29.0.1"), "{f:?}");
    }

    #[test]
    fn improvements_never_fail() {
        let base = report(vec![measurement("a", 1_000_000, 1_000)]);
        let better = report(vec![measurement("a", 500_000, 500)]);
        let opts = CheckOptions {
            baseline: Some(&base),
            ..Default::default()
        };
        let findings = check(&better, &opts);
        assert_eq!(failures(&findings), 0);
        assert!(findings.iter().any(|finding| {
            finding.kind == FindingKind::Warning
                && finding.message.contains("refreshing the baseline")
        }));
    }

    #[test]
    fn only_large_improvements_suggest_refreshing_the_baseline() {
        let base = report(vec![measurement("a", 1_000_000, 1_000)]);
        let ten_percent = report(vec![measurement("a", 900_000, 900)]);
        let eleven_percent = report(vec![measurement("a", 889_000, 889)]);
        let opts = CheckOptions {
            baseline: Some(&base),
            tolerance_pct: 5,
            ..Default::default()
        };
        assert!(check(&ten_percent, &opts).is_empty());
        let findings = check(&eleven_percent, &opts);
        assert_eq!(findings.len(), 2, "{findings:?}");
        assert!(findings
            .iter()
            .all(|finding| finding.kind == FindingKind::Warning));
        assert!(findings.iter().all(|finding| {
            finding.message.contains("more than twice the 5% tolerance")
                && finding.message.contains("refreshing the baseline")
        }));
    }

    #[test]
    fn errors_fail_unless_allowed() {
        let mut m = measurement("a", 1, 1);
        m.outcome = Outcome::Error {
            message: "trap".into(),
        };
        let r = report(vec![m]);
        assert_eq!(failures(&check(&r, &CheckOptions::default())), 1);
        let lenient = CheckOptions {
            fail_on_error: false,
            ..Default::default()
        };
        assert_eq!(failures(&check(&r, &lenient)), 0);
    }

    #[test]
    fn headroom_warnings_are_off_by_default() {
        let budget = Budget::parse("[calls.a]\nfee = 50_000_000\n").unwrap();
        let r = report(vec![measurement("a", 1_000, 300_000)]);
        let f = check(
            &r,
            &CheckOptions {
                budget: Some(&budget),
                ..Default::default()
            },
        );
        assert!(f.is_empty(), "{f:?}");
    }

    #[test]
    fn headroom_warns_when_value_is_below_cap_by_more_than_threshold() {
        let budget = Budget::parse("[calls.a]\ninstructions = 1_000\nfee = 1_000\n").unwrap();
        // instructions = 500 -> exactly 50% headroom (not > 50%); fee = 499 -> 50.1% headroom (> 50%)
        let r = report(vec![measurement("a", 500, 499)]);
        let f = check(
            &r,
            &CheckOptions {
                budget: Some(&budget),
                max_headroom_pct: Some(50),
                ..Default::default()
            },
        );
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].kind, FindingKind::Warning);
        assert!(f[0].message.contains("`a`"), "{f:?}");
        assert!(f[0].message.contains("fee"), "{f:?}");
        assert!(f[0].message.contains("499"), "{f:?}");
        assert!(f[0].message.contains("1000"), "{f:?}");
    }

    #[test]
    fn headroom_includes_wildcard_caps() {
        let budget = Budget::parse("[calls.\"*\"]\nfee = 10_000\n").unwrap();
        let r = report(vec![
            measurement("a", 1_000, 1_000),
            measurement("b", 1_000, 8_000),
        ]);
        let f = check(
            &r,
            &CheckOptions {
                budget: Some(&budget),
                max_headroom_pct: Some(50),
                ..Default::default()
            },
        );
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].kind, FindingKind::Warning);
        assert!(f[0].message.starts_with("`a` fee is 1000"), "{f:?}");
        assert!(f[0].message.contains("10000"), "{f:?}");
    }

    #[test]
    fn budget_parses_byte_units() {
        let budget = Budget::parse(
            r#"
[calls.a]
mem_bytes = "2 MiB"
read_bytes = "64 KiB"
write_bytes = "500 KB"
events_bytes = "512 B"
[calls.b]
mem_bytes = "1 MB"
read_bytes = "1.5 KiB"
write_bytes = "4_096"
"#,
        )
        .unwrap();
        let a = &budget.calls["a"];
        assert_eq!(a["mem_bytes"], 2 * 1_048_576);
        assert_eq!(a["read_bytes"], 64 * 1_024);
        assert_eq!(a["write_bytes"], 500_000);
        assert_eq!(a["events_bytes"], 512);
        let b = &budget.calls["b"];
        assert_eq!(b["mem_bytes"], 1_000_000);
        assert_eq!(b["read_bytes"], 1_536);
        assert_eq!(b["write_bytes"], 4_096);
    }

    #[test]
    fn budget_parses_fee_units_and_fractional_xlm() {
        let budget = Budget::parse(
            r#"
[calls.a]
fee = "500_000 stroops"
[calls.b]
fee = "0.5 XLM"
[calls.c]
fee = "1.25XLM"
[calls.d]
fee = "0.0000001 XLM"
[calls.e]
fee = 50_000
"#,
        )
        .unwrap();
        assert_eq!(budget.calls["a"]["fee"], 500_000);
        assert_eq!(budget.calls["b"]["fee"], 5_000_000);
        assert_eq!(budget.calls["c"]["fee"], 12_500_000);
        assert_eq!(budget.calls["d"]["fee"], 1);
        assert_eq!(budget.calls["e"]["fee"], 50_000);
    }

    #[test]
    fn budget_parses_underscore_strings_for_other_metrics() {
        let budget = Budget::parse(
            r#"
[calls.a]
instructions = "2_000_000"
read_entries = "1_000"
write_entries = 10
"#,
        )
        .unwrap();
        assert_eq!(budget.calls["a"]["instructions"], 2_000_000);
        assert_eq!(budget.calls["a"]["read_entries"], 1_000);
        assert_eq!(budget.calls["a"]["write_entries"], 10);
    }

    #[test]
    fn budget_rejects_mismatched_and_invalid_units() {
        let err = Budget::parse("[calls.a]\nfee = \"4 KiB\"\n").unwrap_err();
        assert!(err.to_string().contains("not valid for `fee`"), "{err}");

        let err = Budget::parse("[calls.a]\nwrite_bytes = \"1 XLM\"\n").unwrap_err();
        assert!(
            err.to_string().contains("not valid for byte metric"),
            "{err}"
        );

        let err = Budget::parse("[calls.a]\ninstructions = \"4 KiB\"\n").unwrap_err();
        assert!(
            err.to_string().contains("not valid for `instructions`"),
            "{err}"
        );

        let err = Budget::parse("[calls.a]\nfee = \"0.00000001 XLM\"\n").unwrap_err();
        assert!(
            err.to_string().contains("whole number of base units"),
            "{err}"
        );

        let err = Budget::parse("[calls.a]\ninstructions = \"1.5\"\n").unwrap_err();
        assert!(err.to_string().contains("must be an integer"), "{err}");
    }

    #[test]
    fn elapsed_ms_is_excluded_from_metrics_budgets_and_baselines() {
        assert_eq!(Metric::from_name("elapsed_ms"), None);
        assert!(Budget::parse("[calls.a]\nelapsed_ms = 1\n").is_err());

        let base = report(vec![measurement("a", 100, 10)]);
        let mut later_m = measurement("a", 100, 10);
        later_m.elapsed_ms = 60_000;
        let current = report(vec![later_m]);
        let findings = check(
            &current,
            &CheckOptions {
                baseline: Some(&base),
                tolerance_pct: 1,
                ..Default::default()
            },
        );
        assert!(findings.is_empty(), "{findings:?}");
    }

    #[test]
    fn patterns_match_any_run_of_characters() {
        for (pattern, name) in [
            ("*", ""),
            ("*", "swap"),
            ("swap_*", "swap_small"),
            ("swap_*", "swap_"),
            ("*_hop", "swap_multi_hop"),
            ("swap_*_hop", "swap_multi_hop"),
            ("*multi*", "swap_multi_hop"),
            ("a*b*c", "a-b-b-c"),
            ("vault *", "vault déposit"),
            ("swap", "swap"),
        ] {
            assert!(matches_pattern(pattern, name), "{pattern} {name}");
        }
        for (pattern, name) in [
            ("swap_*", "swap"),
            ("swap_*", "my_swap_small"),
            ("*_hop", "swap_hops"),
            // The two ends may not share the same text.
            ("one*one", "one"),
            ("a*b*c", "a-c-b"),
            ("swap", "swap_small"),
        ] {
            assert!(!matches_pattern(pattern, name), "{pattern} {name}");
        }
    }

    fn check_budget(budget: &str, calls: &[&str]) -> Vec<Finding> {
        let budget = Budget::parse(budget).unwrap();
        let r = report(calls.iter().map(|c| measurement(c, 1_000, 10)).collect());
        check(
            &r,
            &CheckOptions {
                budget: Some(&budget),
                ..Default::default()
            },
        )
    }

    #[test]
    fn a_pattern_that_matches_no_call_warns() {
        let budget = "[calls.\"swap_*\"]\nfee = 100\n[calls.\"mint_*\"]\nfee = 100\n";
        let f = check_budget(budget, &["swap_small"]);
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].kind, FindingKind::Warning);
        assert_eq!(
            f[0].message,
            "budget pattern `mint_*` matches no call in the scenario"
        );
    }

    #[test]
    fn exact_names_beat_patterns_and_longer_patterns_beat_shorter() {
        // Each cap is different, so the message shows which table applied.
        let f = check_budget(
            r#"
[calls."*"]
instructions = 1
[calls."swap_*"]
instructions = 2
[calls."swap_multi_*"]
instructions = 3
[calls.swap_multi_hop]
instructions = 4
"#,
            &["deposit", "swap_small", "swap_multi_leg", "swap_multi_hop"],
        );
        let caps: Vec<_> = f
            .iter()
            .map(|f| f.message.rsplit(" ").next().unwrap())
            .collect();
        assert_eq!(caps, ["1", "2", "3", "4"], "{f:?}");
    }

    #[test]
    fn equally_specific_patterns_fail_naming_the_call() {
        let budget = "[calls.\"swap_*\"]\nfee = 100\n[calls.\"*_fast\"]\nfee = 100\n";
        let f = check_budget(budget, &["swap_fast", "swap_slow", "send_fast"]);
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].kind, FindingKind::Failure);
        assert!(
            f[0].message.starts_with(
                "`swap_fast` matches budget patterns `*_fast` and `swap_*` equally well"
            ),
            "{f:?}"
        );

        // An exact table, or a more specific pattern, settles the tie.
        for table in ["swap_fast", "swap_f*"] {
            let settled = format!("{budget}[calls.\"{table}\"]\nfee = 100\n");
            let f = check_budget(&settled, &["swap_fast", "swap_slow", "send_fast"]);
            assert!(f.is_empty(), "{f:?}");
        }
    }

    #[test]
    fn changed_inputs_hash_warns_and_skips_regression() {
        let mut old = measurement("transfer", 1_000, 100);
        old.inputs_hash = Some("1111111111111111".into());
        let mut new = measurement("transfer", 10_000, 1_000);
        new.inputs_hash = Some("2222222222222222".into());

        let base = report(vec![old]);
        let curr = report(vec![new]);
        let findings = check(
            &curr,
            &CheckOptions {
                baseline: Some(&base),
                ..CheckOptions::default()
            },
        );
        assert_eq!(failures(&findings), 0);
        assert!(findings.iter().any(|f| {
            f.kind == FindingKind::Warning
                && f.message.contains("`transfer`")
                && f.message.contains("inputs changed")
        }));
    }

    #[test]
    fn missing_inputs_hash_in_older_baseline_still_compares_regressions() {
        let old = measurement("transfer", 1_000, 100);
        let mut new = measurement("transfer", 10_000, 1_000);
        new.inputs_hash = Some("2222222222222222".into());

        let base = report(vec![old]);
        let curr = report(vec![new]);
        let findings = check(
            &curr,
            &CheckOptions {
                baseline: Some(&base),
                ..CheckOptions::default()
            },
        );
        assert!(failures(&findings) > 0);
    }
}
