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
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    #[serde(default)]
    pub calls: BTreeMap<String, CallBudget>,
    #[serde(default)]
    pub tolerance: BTreeMap<String, u32>,
}

/// Metric name to cap. Names are those of `Metric::name`.
pub type CallBudget = BTreeMap<String, i64>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBudget {
    #[serde(default)]
    calls: BTreeMap<String, BTreeMap<String, RawCap>>,
    #[serde(default)]
    tolerance: BTreeMap<String, u32>,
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
        let mut tolerance = BTreeMap::new();
        for (metric_name, pct) in raw.tolerance {
            if Metric::from_name(&metric_name).is_none() {
                return Err(BudgetError::UnknownMetric {
                    call: "tolerance".to_string(),
                    metric: metric_name,
                    known: METRICS.map(Metric::name).join(", "),
                });
            }
            tolerance.insert(metric_name, pct);
        }
        Ok(Budget { calls, tolerance })
    }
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
    /// Per-metric tolerance overrides in percent (override `[tolerance]` and `tolerance_pct`).
    pub metric_tolerances: BTreeMap<Metric, u32>,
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
            metric_tolerances: BTreeMap::new(),
            warn_at_pct: 80,
            fail_on_error: true,
            max_headroom_pct: None,
        }
    }
}

/// Parsed value of a single `--tolerance` CLI argument: either a default
/// percentage (e.g. `5`) or one or more comma-separated `metric=pct` overrides
/// (e.g. `fee=15,write_bytes=0`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToleranceArg {
    Default(u32),
    Overrides(Vec<(Metric, u32)>),
}

/// Parses one `--tolerance` CLI argument.
pub fn parse_tolerance_arg(raw: &str) -> Result<ToleranceArg, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty --tolerance value".to_string());
    }
    if !trimmed.contains('=') && !trimmed.contains(',') {
        let pct = trimmed.parse::<u32>().map_err(|_| {
            format!("invalid tolerance `{trimmed}` (expected an integer percentage or metric=pct)")
        })?;
        return Ok(ToleranceArg::Default(pct));
    }
    let mut overrides = Vec::new();
    for entry in trimmed.split(',') {
        let entry = entry.trim();
        let Some((name, val)) = entry.split_once('=') else {
            return Err(format!(
                "invalid tolerance `{entry}` (expected metric=pct, e.g. fee=15)"
            ));
        };
        let name = name.trim();
        let val = val.trim();
        let Some(metric) = Metric::from_name(name) else {
            return Err(format!(
                "unknown metric `{name}` in --tolerance (known: {})",
                METRICS.map(Metric::name).join(", ")
            ));
        };
        let pct = val
            .parse::<u32>()
            .map_err(|_| format!("invalid tolerance `{val}` for metric `{name}` (expected a non-negative integer percentage)"))?;
        overrides.push((metric, pct));
    }
    Ok(ToleranceArg::Overrides(overrides))
}

impl CheckOptions<'_> {
    /// Returns the effective tolerance percentage for a metric:
    /// CLI per-metric override > budget `[tolerance]` table > default `tolerance_pct`.
    pub fn effective_tolerance(&self, metric: Metric) -> u32 {
        if let Some(&pct) = self.metric_tolerances.get(&metric) {
            return pct;
        }
        if let Some(budget) = self.budget {
            if let Some(&pct) = budget.tolerance.get(metric.name()) {
                return pct;
            }
        }
        self.tolerance_pct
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
        let wildcard = budget.calls.get("*");
        for m in &report.measurements {
            let Some(caps) = budget.calls.get(&m.name).or(wildcard) else {
                continue;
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
            if report.get(call).is_none() {
                out.push(finding(
                    FindingKind::Warning,
                    format!("budget names `{call}`, which the scenario does not run"),
                ));
            }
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
            for metric in METRICS {
                let tol = options.effective_tolerance(metric);
                let (old, new) = (metric.value(before), metric.value(m));
                if new > old
                    && (i128::from(new) - i128::from(old)) * 100 > i128::from(old) * i128::from(tol)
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
                            "`{}` {} went from {old} to {new} ({pct}), over the {tol}% tolerance",
                            m.name,
                            metric.name(),
                        ),
                    ));
                } else if old > 0
                    && new < old
                    && (i128::from(old) - i128::from(new)) * 100
                        > i128::from(old) * i128::from(tol) * 2
                {
                    out.push(finding(
                        FindingKind::Warning,
                        format!(
                            "`{}` {} dropped from {old} to {new}, more than twice the {tol}% tolerance; consider refreshing the baseline",
                            m.name,
                            metric.name(),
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
            metric_tolerances: BTreeMap::new(),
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
    fn per_metric_tolerance_overrides_default_from_cli_and_budget() {
        let base = report(vec![measurement("a", 1_000, 100)]);
        let mut curr_m = measurement("a", 1_030, 112);
        curr_m.resources.write_bytes = 121;
        let curr = report(vec![curr_m]);

        let budget = Budget::parse("[tolerance]\nfee = 15\nwrite_bytes = 0\n").unwrap();
        let opts = CheckOptions {
            budget: Some(&budget),
            baseline: Some(&base),
            tolerance_pct: 5,
            ..Default::default()
        };
        let findings = check(&curr, &opts);
        assert!(
            findings
                .iter()
                .any(|f| f.kind == FindingKind::Failure && f.message.contains("write_bytes")),
            "{findings:?}"
        );
        assert!(
            !findings.iter().any(|f| f.message.contains("fee")),
            "{findings:?}"
        );

        let mut cli_tols = BTreeMap::new();
        cli_tols.insert(Metric::WriteBytes, 5);
        let opts2 = CheckOptions {
            budget: Some(&budget),
            baseline: Some(&base),
            tolerance_pct: 5,
            metric_tolerances: cli_tols,
            ..Default::default()
        };
        let findings2 = check(&curr, &opts2);
        assert!(findings2.is_empty(), "{findings2:?}");
    }

    #[test]
    fn parse_tolerance_arg_handles_default_and_overrides() {
        assert_eq!(parse_tolerance_arg("5").unwrap(), ToleranceArg::Default(5));
        assert_eq!(
            parse_tolerance_arg("fee=15,write_bytes=0").unwrap(),
            ToleranceArg::Overrides(vec![(Metric::Fee, 15), (Metric::WriteBytes, 0)])
        );
        assert!(parse_tolerance_arg("gas=10").is_err());
        assert!(parse_tolerance_arg("fee=-1").is_err());
    }

    #[test]
    fn budget_tolerance_rejects_unknown_metric() {
        assert!(Budget::parse("[tolerance]\ngas = 10\n").is_err());
    }
}
