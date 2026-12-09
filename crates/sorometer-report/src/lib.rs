//! The report side of sorometer: what a run measured, how it is printed, and
//! how it is checked against budgets, baselines and network limits.
//!
//! This crate has no Soroban dependency, so reports can be compared and
//! rendered without building the host.

pub mod budget;
pub mod model;
pub mod render;

pub use budget::{
    check, parse_tolerance_arg, Budget, CallBudget, CheckOptions, Finding, FindingKind,
    ToleranceArg,
};
pub use model::{
    Fee, Limits, Measurement, Metric, Outcome, Report, ReportError, Resources, METRICS,
};
pub use render::{
    render, render_diff, render_diff_sorted, render_diff_with_human_bytes, render_findings,
    render_sorted, render_with_human_bytes, Format,
};
