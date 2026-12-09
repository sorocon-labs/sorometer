//! `sorometer`: measure what Soroban contract calls cost, compare against a
//! baseline or budget, and exit non-zero when something grew too much.

use std::{collections::HashSet, fs, path::PathBuf, process::ExitCode, sync::OnceLock};

use clap::{Parser, Subcommand};
use sorometer_core::Scenario;
use sorometer_report::{
    check, render_diff_sorted, render_findings, render_sorted, Budget, CheckOptions, Finding,
    FindingKind, Format, Metric, Report, METRICS,
};

mod color;

const STARTER: &str = include_str!("starter.toml");

/// `sorometer x.y.z (soroban-sdk a.b.c)`: measurements depend on the Soroban
/// host the binary was built with, so the version names both.
fn version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        format!(
            "{} (soroban-sdk {})",
            env!("CARGO_PKG_VERSION"),
            sorometer_core::SOROBAN_SDK_VERSION
        )
    })
}

#[derive(Parser)]
#[command(name = "sorometer", version = version(), about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Args)]
struct CheckArgs {
    /// Fail when a metric grows more than this many percent over the baseline.
    #[arg(long, default_value_t = 5)]
    tolerance: u32,
    /// Warn when a call uses at least this share of a network limit, in percent (1-100).
    #[arg(long, default_value_t = 80, value_parser = clap::value_parser!(u32).range(1..=100))]
    warn_at: u32,
    /// Output format: table, markdown or json.
    #[arg(long, default_value = "table")]
    format: String,
    /// Show byte metrics with binary units in table and Markdown output; JSON remains raw.
    #[arg(long)]
    human: bool,
    /// Sort table and Markdown rows by a metric, largest first (JSON keeps scenario order).
    #[arg(long)]
    sort: Option<String>,
    /// Print only the findings, and nothing when every check passed. The exit
    /// code is unchanged. Ignored with `--format json`.
    #[arg(short, long)]
    quiet: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Run a scenario and report what each call costs.
    Run {
        /// Scenario file.
        #[arg(short, long, default_value = "sorometer.toml")]
        config: PathBuf,
        /// Also write the report as JSON to this file (use it as a baseline later).
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// A previous JSON report to compare with.
        #[arg(long)]
        baseline: Option<PathBuf>,
        /// A TOML file of per-call caps.
        #[arg(long)]
        budget: Option<PathBuf>,
        /// Report failing calls without failing the run.
        #[arg(long)]
        allow_errors: bool,
        /// Warn when a measured value is below its budget cap by more than this share, in percent (1-100).
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=100))]
        max_headroom: Option<u32>,
        /// Filter output and checks to the named call(s) (repeatable); every call still runs.
        #[arg(long)]
        only: Vec<String>,
        #[command(flatten)]
        check: CheckArgs,
    },
    /// Compare two JSON reports, for example main against a pull request:
    /// each call's before and after values and the change.
    Compare {
        baseline: PathBuf,
        current: PathBuf,
        #[command(flatten)]
        check: CheckArgs,
    },
    /// Write a starter sorometer.toml.
    Init {
        #[arg(default_value = "sorometer.toml")]
        path: PathBuf,
        /// Overwrite an existing file.
        #[arg(long)]
        force: bool,
    },
}

/// Exit codes: 0 clean, 1 a check failed, 2 the run itself failed.
fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
    }
}

fn read_report(path: &PathBuf) -> Result<Report, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
    Report::from_json(&text).map_err(|e| format!("{} {e}", path.display()))
}

fn format_of(name: &str) -> Result<Format, String> {
    Format::from_name(name)
        .ok_or_else(|| format!("unknown format `{name}` (table, markdown or json)"))
}

fn sort_of(name: Option<&str>) -> Result<Option<Metric>, String> {
    match name {
        None => Ok(None),
        Some(n) => Metric::from_name(n).map(Some).ok_or_else(|| {
            format!(
                "unknown metric `{n}` (valid: {})",
                METRICS.map(Metric::name).join(", ")
            )
        }),
    }
}

/// Prints the rendered output, or with `--quiet` only the findings, and
/// returns whether every check passed.
fn print_result(
    rendered: impl FnOnce() -> String,
    findings: &[Finding],
    format: Format,
    quiet: bool,
) -> bool {
    let colour = format != Format::Json && color::for_stdout();
    if quiet && format != Format::Json {
        print!(
            "{}",
            color::paint(&render_findings(findings, format), colour)
        );
    } else {
        println!("{}", color::paint(&rendered(), colour));
    }
    !findings.iter().any(|f| f.kind == FindingKind::Failure)
}

fn report_and_check(
    report: &Report,
    options: &CheckOptions,
    format: Format,
    quiet: bool,
    human_bytes: bool,
    sort_by: Option<Metric>,
) -> bool {
    let findings = check(report, options);
    print_result(
        || render_sorted(report, &findings, format, human_bytes, sort_by),
        &findings,
        format,
        quiet,
    )
}

fn run(cli: Cli) -> Result<bool, String> {
    match cli.command {
        Command::Run {
            config,
            output,
            baseline,
            budget,
            allow_errors,
            max_headroom,
            only,
            check,
        } => {
            let format = format_of(&check.format)?;
            let sort_by = sort_of(check.sort.as_deref())?;
            let scenario = Scenario::load(&config).map_err(|e| e.to_string())?;
            let keep: Option<HashSet<&str>> = if only.is_empty() {
                None
            } else {
                let known: HashSet<&str> = scenario.calls.iter().map(|c| c.name.as_str()).collect();
                for name in &only {
                    if !known.contains(name.as_str()) {
                        let available = scenario
                            .calls
                            .iter()
                            .map(|c| c.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ");
                        return Err(format!(
                            "unknown call `{name}` in --only (known: {available})"
                        ));
                    }
                }
                Some(only.iter().map(String::as_str).collect())
            };
            let mut report = sorometer_core::run(&scenario).map_err(|e| e.to_string())?;
            if let Some(keep) = &keep {
                report
                    .measurements
                    .retain(|m| keep.contains(m.name.as_str()));
            }
            if let Some(path) = &output {
                let json = serde_json::to_string_pretty(&report).expect("reports always serialize");
                fs::write(path, json + "\n")
                    .map_err(|e| format!("can't write {}: {e}", path.display()))?;
            }
            let mut baseline = baseline.as_ref().map(read_report).transpose()?;
            if let (Some(keep), Some(base)) = (&keep, baseline.as_mut()) {
                base.measurements.retain(|m| keep.contains(m.name.as_str()));
            }
            let mut budget = budget
                .map(|p| {
                    fs::read_to_string(&p)
                        .map_err(|e| format!("can't read {}: {e}", p.display()))
                        .and_then(|t| Budget::parse(&t).map_err(|e| e.to_string()))
                })
                .transpose()?;
            if let (Some(keep), Some(b)) = (&keep, budget.as_mut()) {
                b.calls
                    .retain(|name, _| name == "*" || keep.contains(name.as_str()));
            }
            let options = CheckOptions {
                budget: budget.as_ref(),
                baseline: baseline.as_ref(),
                tolerance_pct: check.tolerance,
                warn_at_pct: check.warn_at,
                fail_on_error: !allow_errors,
                max_headroom_pct: max_headroom,
            };
            Ok(report_and_check(
                &report,
                &options,
                format,
                check.quiet,
                check.human,
                sort_by,
            ))
        }
        Command::Compare {
            baseline,
            current,
            check,
        } => {
            let format = format_of(&check.format)?;
            let sort_by = sort_of(check.sort.as_deref())?;
            let baseline = read_report(&baseline)?;
            let current = read_report(&current)?;
            let options = CheckOptions {
                baseline: Some(&baseline),
                tolerance_pct: check.tolerance,
                warn_at_pct: check.warn_at,
                ..Default::default()
            };
            let findings = sorometer_report::check(&current, &options);
            Ok(print_result(
                || render_diff_sorted(&baseline, &current, &findings, format, check.human, sort_by),
                &findings,
                format,
                check.quiet,
            ))
        }
        Command::Init { path, force } => {
            if path.exists() && !force {
                return Err(format!(
                    "{} already exists; pass --force to overwrite it",
                    path.display()
                ));
            }
            fs::write(&path, STARTER)
                .map_err(|e| format!("can't write {}: {e}", path.display()))?;
            println!(
                "Wrote {}. Point `wasm` at your contract and run `sorometer run`.",
                path.display()
            );
            Ok(true)
        }
    }
}
