//! `sorometer`: measure what Soroban contract calls cost, compare against a
//! baseline or budget, and exit non-zero when something grew too much.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::OnceLock,
};

use clap::{Parser, Subcommand};
use sorometer_core::Scenario;
use sorometer_report::{
    check, render_diff_with_options, render_findings, render_with_options, Budget, CheckOptions,
    Finding, FindingKind, Format, Metric, RenderOptions, Report, METRICS,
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
    /// Exit with code 1 if there are any warnings, as if they were failures.
    #[arg(long)]
    deny_warnings: bool,
    /// Output format: table, markdown or json.
    #[arg(long, default_value = "table")]
    format: String,
    /// Show byte metrics with binary units in table and Markdown output; JSON remains raw.
    #[arg(long)]
    human: bool,
    /// Sort table and Markdown rows by a metric, largest first (JSON keeps scenario order).
    #[arg(long)]
    sort: Option<String>,
    /// Show how long each call took (in ms) in table and Markdown output.
    #[arg(long)]
    time: bool,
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
        #[arg(short, long)]
        config: Option<PathBuf>,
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
        #[command(flatten)]
        check: CheckArgs,
    },
    /// Compare two JSON reports, for example main against a pull request:
    /// each call's before and after values and the change.
    Compare {
        baseline: PathBuf,
        current: PathBuf,
        /// A TOML file of per-call caps.
        #[arg(long)]
        budget: Option<PathBuf>,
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
    /// Validate a scenario (and optional budget) without deploying or running contracts.
    Check {
        /// Scenario file.
        #[arg(short, long)]
        config: Option<PathBuf>,
        /// A TOML file of per-call caps.
        #[arg(long)]
        budget: Option<PathBuf>,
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

fn read_budget(path: &Path) -> Result<Budget, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
    Budget::parse(&text).map_err(|e| format!("{} {e}", path.display()))
}

fn find_config_file() -> Result<PathBuf, String> {
    let mut directory =
        env::current_dir().map_err(|e| format!("can't determine current directory: {e}"))?;
    let mut searched = Vec::new();

    loop {
        searched.push(directory.display().to_string());
        let candidate = directory.join("sorometer.toml");
        if candidate.is_file() {
            eprintln!("Using scenario file: {}", candidate.display());
            return Ok(candidate);
        }
        if directory.join(".git").exists() {
            break;
        }
        let Some(parent) = directory.parent() else {
            break;
        };
        directory = parent.to_path_buf();
    }

    Err(format!(
        "can't find sorometer.toml; searched directories: {}",
        searched.join(", ")
    ))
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
/// returns whether every check passed. With `deny_warnings`, any warning
/// counts as a failure.
fn print_result(
    rendered: impl FnOnce() -> String,
    findings: &[Finding],
    format: Format,
    quiet: bool,
    deny_warnings: bool,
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
    let count = |kind| findings.iter().filter(|f| f.kind == kind).count();
    let warnings = count(FindingKind::Warning);
    let denied = deny_warnings && warnings > 0;
    if denied {
        let plural = if warnings == 1 { "" } else { "s" };
        let summary = format!("{warnings} warning{plural} treated as failures (--deny-warnings)");
        // JSON on stdout has to stay parseable.
        if format == Format::Json {
            eprintln!("{summary}");
        } else {
            println!("\n{summary}");
        }
    }
    count(FindingKind::Failure) == 0 && !denied
}

fn report_and_check(
    report: &Report,
    options: &CheckOptions,
    format: Format,
    quiet: bool,
    deny_warnings: bool,
    render_options: RenderOptions,
) -> bool {
    let findings = check(report, options);
    print_result(
        || render_with_options(report, &findings, format, render_options),
        &findings,
        format,
        quiet,
        deny_warnings,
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
            check,
        } => {
            let format = format_of(&check.format)?;
            let sort_by = sort_of(check.sort.as_deref())?;
            let config = match config {
                Some(path) => path,
                None => find_config_file()?,
            };
            let scenario = Scenario::load(&config).map_err(|e| e.to_string())?;
            for warning in scenario.warnings() {
                eprintln!("warning: {warning}");
            }
            let report = sorometer_core::run(&scenario).map_err(|e| e.to_string())?;
            if let Some(path) = &output {
                let json = serde_json::to_string_pretty(&report).expect("reports always serialize");
                fs::write(path, json + "\n")
                    .map_err(|e| format!("can't write {}: {e}", path.display()))?;
            }
            let baseline = baseline.as_ref().map(read_report).transpose()?;
            let budget = budget.as_deref().map(read_budget).transpose()?;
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
                check.deny_warnings,
                RenderOptions {
                    human_bytes: check.human,
                    sort_by,
                    show_time: check.time,
                },
            ))
        }
        Command::Compare {
            baseline,
            current,
            budget,
            check,
        } => {
            let format = format_of(&check.format)?;
            let sort_by = sort_of(check.sort.as_deref())?;
            let baseline = read_report(&baseline)?;
            let current = read_report(&current)?;
            let budget = budget.as_deref().map(read_budget).transpose()?;
            let options = CheckOptions {
                budget: budget.as_ref(),
                baseline: Some(&baseline),
                tolerance_pct: check.tolerance,
                warn_at_pct: check.warn_at,
                ..Default::default()
            };
            let findings = sorometer_report::check(&current, &options);
            Ok(print_result(
                || {
                    render_diff_with_options(
                        &baseline,
                        &current,
                        &findings,
                        format,
                        RenderOptions {
                            human_bytes: check.human,
                            sort_by,
                            show_time: check.time,
                        },
                    )
                },
                &findings,
                format,
                check.quiet,
                check.deny_warnings,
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
        Command::Check { config, budget } => {
            let mut problems = Vec::new();
            let config = match config {
                Some(path) => Some(path),
                None => match find_config_file() {
                    Ok(path) => Some(path),
                    Err(err) => {
                        problems.push(err);
                        None
                    }
                },
            };

            let scenario = match config {
                Some(path) => match Scenario::load(&path) {
                    Ok(s) => Some(s),
                    Err(err) => {
                        problems.push(err.to_string());
                        None
                    }
                },
                None => None,
            };

            if let Some(ref s) = scenario {
                for contract in &s.contracts {
                    let wasm = s.wasm_path(contract);
                    if !wasm.is_file() {
                        problems.push(format!(
                            "contract `{}` wasm not found: {}",
                            contract.name,
                            wasm.display()
                        ));
                    }
                }
                for warning in s.warnings() {
                    eprintln!("warning: {warning}");
                }
            }

            if let Some(budget_path) = budget {
                match read_budget(&budget_path) {
                    Ok(parsed_budget) => {
                        if let Some(ref s) = scenario {
                            let call_names: Vec<&str> =
                                s.calls.iter().map(|c| c.name.as_str()).collect();
                            for warning in parsed_budget.unused_entries(&call_names) {
                                eprintln!("warning: {warning}");
                            }
                        }
                    }
                    Err(err) => problems.push(err),
                }
            }

            if problems.is_empty() {
                println!("ok");
                Ok(true)
            } else {
                Err(problems.join("\nerror: "))
            }
        }
    }
}
