use crate::budget::{Finding, FindingKind};
use crate::model::{Metric, Outcome, Report, METRICS};

/// Output formats for `sorometer run` and `sorometer compare`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Table,
    Markdown,
    Json,
}

impl Format {
    pub fn from_name(name: &str) -> Option<Format> {
        match name {
            "table" => Some(Format::Table),
            "markdown" | "md" => Some(Format::Markdown),
            "json" => Some(Format::Json),
            _ => None,
        }
    }
}

/// Options that control table and Markdown rendering. JSON output always
/// retains raw values and scenario order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderOptions {
    pub human_bytes: bool,
    pub sort_by: Option<Metric>,
    pub show_time: bool,
    pub show_totals: bool,
}

const COLUMNS: [Metric; 6] = [
    Metric::Instructions,
    Metric::MemBytes,
    Metric::LedgerEntries,
    Metric::WriteBytes,
    Metric::EventsBytes,
    Metric::Fee,
];

fn header(metric: Metric) -> &'static str {
    match metric {
        Metric::Instructions => "CPU instructions",
        Metric::MemBytes => "Memory",
        Metric::ReadEntries => "Disk reads",
        Metric::WriteEntries => "Writes",
        Metric::LedgerEntries => "Entries",
        Metric::ReadBytes => "Read bytes",
        Metric::WriteBytes => "Write bytes",
        Metric::EventsBytes => "Event bytes",
        Metric::Fee => "Fee (stroops)",
    }
}

/// Groups digits in thousands: 1234567 -> "1,234,567".
pub fn thousands(n: i64) -> String {
    thousands_i128(i128::from(n))
}

fn thousands_i128(n: i128) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

#[cfg(test)]
fn human_size(n: i64) -> String {
    human_size_i128(i128::from(n))
}

fn human_size_i128(n: i128) -> String {
    const UNITS: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    let magnitude = n.unsigned_abs();
    if magnitude < 1024 {
        return format!("{} B", thousands_i128(n));
    }

    let mut value = magnitude as f64;
    let mut unit = 0;
    while value >= 1023.995 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let sign = if n < 0 { "-" } else { "" };
    format!("{sign}{value:.2} {}", UNITS[unit])
}

fn value(metric: Metric, n: i64, human_bytes: bool) -> String {
    value_i128(metric, i128::from(n), human_bytes)
}

fn value_i128(metric: Metric, n: i128, human_bytes: bool) -> String {
    if human_bytes
        && matches!(
            metric,
            Metric::MemBytes | Metric::ReadBytes | Metric::WriteBytes | Metric::EventsBytes
        )
    {
        human_size_i128(n)
    } else {
        thousands_i128(n)
    }
}

/// A value with its share of the network limit, like "1,234 (3%)".
fn cell(report: &Report, metric: Metric, n: i64, human_bytes: bool) -> String {
    match metric.limit(&report.limits) {
        Some(limit) if limit > 0 => {
            let pct = i128::from(n) * 100 / i128::from(limit);
            format!("{} ({pct}%)", value(metric, n, human_bytes))
        }
        _ => value(metric, n, human_bytes),
    }
}

fn ordered_measurements(
    report: &Report,
    sort_by: Option<Metric>,
) -> Vec<&crate::model::Measurement> {
    let mut items: Vec<&crate::model::Measurement> = report.measurements.iter().collect();
    if let Some(metric) = sort_by {
        items.sort_by(|a, b| match (&a.outcome, &b.outcome) {
            (Outcome::Ok, Outcome::Ok) => metric.value(b).cmp(&metric.value(a)),
            (Outcome::Ok, Outcome::Error { .. }) => std::cmp::Ordering::Less,
            (Outcome::Error { .. }, Outcome::Ok) => std::cmp::Ordering::Greater,
            (Outcome::Error { .. }, Outcome::Error { .. }) => std::cmp::Ordering::Equal,
        });
    }
    items
}

fn elapsed_cell(elapsed_ms: u64) -> String {
    thousands(i64::try_from(elapsed_ms).unwrap_or(i64::MAX))
}

fn rows(report: &Report, options: RenderOptions) -> Vec<Vec<String>> {
    let blank_cols = COLUMNS.len() + usize::from(options.show_time);
    ordered_measurements(report, options.sort_by)
        .into_iter()
        .map(|m| {
            let mut row = vec![m.name.clone()];
            match &m.outcome {
                Outcome::Ok => {
                    row.extend(
                        COLUMNS
                            .iter()
                            .map(|&c| cell(report, c, c.value(m), options.human_bytes)),
                    );
                    if options.show_time {
                        row.push(elapsed_cell(m.elapsed_ms));
                    }
                }
                // The message goes under the table, so a long error does not
                // widen every column.
                Outcome::Error { .. } => {
                    row.extend(std::iter::repeat_n("-".to_string(), blank_cols));
                }
            }
            row
        })
        .collect()
}

fn errors(report: &Report) -> Vec<String> {
    report
        .measurements
        .iter()
        .filter_map(|m| match &m.outcome {
            Outcome::Error { message } => Some(format!("`{}` failed: {message}", m.name)),
            Outcome::Ok => None,
        })
        .collect()
}

fn headers(show_time: bool) -> Vec<String> {
    let mut h = vec!["Call".to_string()];
    h.extend(COLUMNS.iter().map(|&c| header(c).to_string()));
    if show_time {
        h.push("Time (ms)".to_string());
    }
    h
}

/// Lines of a plain-text table: the first column left-aligned, the rest
/// right-aligned, each as wide as its widest cell.
fn aligned(headers: &[String], rows: &[Vec<String>]) -> Vec<String> {
    let mut widths: Vec<usize> = headers.iter().map(|h| h.len()).collect();
    for row in rows {
        for (i, c) in row.iter().enumerate() {
            widths[i] = widths[i].max(c.len());
        }
    }
    let line = |cells: &[String]| {
        cells
            .iter()
            .enumerate()
            .map(|(i, c)| {
                if i == 0 {
                    format!("{c:<w$}", w = widths[i])
                } else {
                    format!("{c:>w$}", w = widths[i])
                }
            })
            .collect::<Vec<_>>()
            .join("  ")
            .trim_end()
            .to_string()
    };
    let mut out = vec![line(headers)];
    out.extend(rows.iter().map(|r| line(r)));
    out
}

/// Lines of a Markdown table.
fn markdown_table(headers: &[String], rows: &[Vec<String>]) -> Vec<String> {
    let mut out = vec![
        format!("| {} |", headers.join(" | ")),
        format!("|{}", "---|".repeat(headers.len())),
    ];
    for row in rows {
        let cells: Vec<String> = row.iter().map(|c| markdown_cell(c)).collect();
        out.push(format!("| {} |", cells.join(" | ")));
    }
    out
}

fn totals_row(report: &Report, options: RenderOptions) -> (Vec<String>, usize) {
    let mut sums = [0i128; COLUMNS.len()];
    let mut total_ms: i128 = 0;
    let mut failed = 0usize;

    for m in &report.measurements {
        match &m.outcome {
            Outcome::Ok => {
                for (i, &c) in COLUMNS.iter().enumerate() {
                    sums[i] += i128::from(c.value(m));
                }
                total_ms += i128::from(m.elapsed_ms);
            }
            Outcome::Error { .. } => {
                failed += 1;
            }
        }
    }

    let mut row = vec!["total".to_string()];
    row.extend(
        COLUMNS
            .iter()
            .enumerate()
            .map(|(i, &c)| value_i128(c, sums[i], options.human_bytes)),
    );
    if options.show_time {
        row.push(thousands_i128(total_ms));
    }
    (row, failed)
}

fn totals_note(failed: usize) -> Option<String> {
    if failed == 0 {
        None
    } else if failed == 1 {
        Some("Note: total excludes 1 failed call.".to_string())
    } else {
        Some(format!("Note: total excludes {failed} failed calls."))
    }
}

fn table(report: &Report, options: RenderOptions) -> String {
    let mut table_rows = rows(report, options);
    let failed_in_totals = if options.show_totals {
        let (total, failed) = totals_row(report, options);
        table_rows.push(total);
        failed
    } else {
        0
    };
    let mut out = aligned(&headers(options.show_time), &table_rows);
    out.extend(errors(report));
    if let Some(note) = totals_note(failed_in_totals) {
        out.push(note);
    }
    out.push(String::new());
    out.push(format!(
        "Percentages are of the per-transaction limit ({}).",
        report.limits.source
    ));
    out.join("\n")
}

/// Keeps a value inside one Markdown table cell.
fn markdown_cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

fn markdown(report: &Report, options: RenderOptions) -> String {
    let mut table_rows = rows(report, options);
    let failed_in_totals = if options.show_totals {
        let (total, failed) = totals_row(report, options);
        table_rows.push(total);
        failed
    } else {
        0
    };
    let mut out = markdown_table(&headers(options.show_time), &table_rows);
    let failed = errors(report);
    if !failed.is_empty() {
        out.push(String::new());
        out.extend(failed);
    }
    if let Some(note) = totals_note(failed_in_totals) {
        out.push(String::new());
        out.push(note);
    }
    out.push(String::new());
    out.push(format!(
        "Percentages are of the per-transaction limit ({}).",
        report.limits.source
    ));
    out.join("\n")
}

/// The findings from `budget::check` alone, one per line: what `--quiet`
/// prints. Empty when there are none.
pub fn render_findings(findings: &[Finding], format: Format) -> String {
    let bullet = if format == Format::Markdown { "- " } else { "" };
    findings
        .iter()
        .map(|f| {
            let mark = match f.kind {
                FindingKind::Warning => "warning",
                FindingKind::Failure => "FAIL",
            };
            format!("{bullet}{mark}: {}\n", f.message)
        })
        .collect()
}

/// Appends the findings from `budget::check` under a rendered table.
fn push_findings(out: &mut String, findings: &[Finding], format: Format) {
    if findings.is_empty() {
        return;
    }
    out.push_str("\n\n");
    out.push_str(&render_findings(findings, format));
}

/// Renders a report, followed by any findings from `budget::check`.
pub fn render(report: &Report, findings: &[Finding], format: Format) -> String {
    render_with_human_bytes(report, findings, format, false)
}

/// Renders a report, optionally formatting byte metrics with binary units.
/// JSON output always retains raw numeric values.
pub fn render_with_human_bytes(
    report: &Report,
    findings: &[Finding],
    format: Format,
    human_bytes: bool,
) -> String {
    render_sorted(report, findings, format, human_bytes, None)
}

/// Renders a report, optionally formatting byte metrics with binary units and
/// sorting table/Markdown rows by `sort_by` (largest first). JSON always keeps
/// scenario order and raw numeric values.
pub fn render_sorted(
    report: &Report,
    findings: &[Finding],
    format: Format,
    human_bytes: bool,
    sort_by: Option<Metric>,
) -> String {
    render_with_options(
        report,
        findings,
        format,
        RenderOptions {
            human_bytes,
            sort_by,
            show_time: false,
            show_totals: false,
        },
    )
}

/// Renders a report with [`RenderOptions`].
pub fn render_with_options(
    report: &Report,
    findings: &[Finding],
    format: Format,
    options: RenderOptions,
) -> String {
    let mut out = match format {
        Format::Json => {
            return serde_json::to_string_pretty(report).expect("reports always serialize")
        }
        Format::Table => table(report, options),
        Format::Markdown => markdown(report, options),
    };
    push_findings(&mut out, findings, format);
    out
}

// === Diffs

/// A diff cell: the value alone when it did not change, otherwise
/// "before -> after (+x.y%)".
fn change(metric: Metric, old: i64, new: i64, human_bytes: bool) -> String {
    if old == new {
        return value(metric, new, human_bytes);
    }
    let pct = if old == 0 {
        "new".to_string()
    } else {
        // Tenths of a percent, so a small change does not read as 0%.
        let permille = (i128::from(new) - i128::from(old)) * 1000 / i128::from(old);
        let sign = if new < old { "-" } else { "+" };
        let p = permille.unsigned_abs();
        format!("{sign}{}.{}%", p / 10, p % 10)
    };
    format!(
        "{} -> {} ({pct})",
        value(metric, old, human_bytes),
        value(metric, new, human_bytes)
    )
}

/// One row per call in `current`, then one per call that only `baseline`
/// has, and a summary of what changed.
fn diff_rows(
    baseline: &Report,
    current: &Report,
    options: RenderOptions,
) -> (Vec<Vec<String>>, String) {
    let blank_cols = COLUMNS.len() + usize::from(options.show_time);
    let blank = || std::iter::repeat_n("-".to_string(), blank_cols);
    let values = |m: &crate::model::Measurement| {
        let mut row: Vec<String> = COLUMNS
            .iter()
            .map(|&c| value(c, c.value(m), options.human_bytes))
            .collect();
        if options.show_time {
            row.push(elapsed_cell(m.elapsed_ms));
        }
        row
    };
    let (mut changed, mut unchanged, mut added, mut removed) = (0, 0, 0, 0);
    let mut rows = Vec::new();
    for m in ordered_measurements(current, options.sort_by) {
        let mut row = Vec::new();
        match (baseline.get(&m.name), &m.outcome) {
            // The error is listed under the table.
            (_, Outcome::Error { .. }) => {
                row.push(m.name.clone());
                row.extend(blank());
            }
            (Some(before), Outcome::Ok) if before.outcome == Outcome::Ok => {
                // Count every metric, not only the columns shown.
                if METRICS.iter().any(|x| x.value(before) != x.value(m)) {
                    changed += 1;
                } else {
                    unchanged += 1;
                }
                row.push(m.name.clone());
                row.extend(
                    COLUMNS
                        .iter()
                        .map(|&c| change(c, c.value(before), c.value(m), options.human_bytes)),
                );
                if options.show_time {
                    row.push(elapsed_cell(m.elapsed_ms));
                }
            }
            (Some(_), Outcome::Ok) => {
                row.push(format!("{} (failed in baseline)", m.name));
                row.extend(values(m));
            }
            (None, Outcome::Ok) => {
                added += 1;
                row.push(format!("{} (new)", m.name));
                row.extend(values(m));
            }
        }
        rows.push(row);
    }
    for before in &baseline.measurements {
        if current.get(&before.name).is_none() {
            removed += 1;
            let mut row = vec![format!("{} (removed)", before.name)];
            row.extend(blank());
            rows.push(row);
        }
    }
    let summary = format!(
        "Against the baseline: {changed} changed, {unchanged} unchanged, {added} new, {removed} removed. Changes are relative to the baseline value."
    );
    (rows, summary)
}

/// Renders `current` against `baseline`: each cell shows the baseline value,
/// the current value and the change, so improvements show as well as
/// regressions. Findings follow. JSON output is the current report, as with
/// [`render`].
pub fn render_diff(
    baseline: &Report,
    current: &Report,
    findings: &[Finding],
    format: Format,
) -> String {
    render_diff_with_human_bytes(baseline, current, findings, format, false)
}

/// Renders a report diff, optionally formatting byte metrics with binary
/// units. JSON output always retains raw numeric values.
pub fn render_diff_with_human_bytes(
    baseline: &Report,
    current: &Report,
    findings: &[Finding],
    format: Format,
    human_bytes: bool,
) -> String {
    render_diff_sorted(baseline, current, findings, format, human_bytes, None)
}

/// Renders a diff between `baseline` and `current`, optionally sorting table
/// and Markdown rows by `sort_by` (largest first). JSON keeps scenario order.
pub fn render_diff_sorted(
    baseline: &Report,
    current: &Report,
    findings: &[Finding],
    format: Format,
    human_bytes: bool,
    sort_by: Option<Metric>,
) -> String {
    render_diff_with_options(
        baseline,
        current,
        findings,
        format,
        RenderOptions {
            human_bytes,
            sort_by,
            show_time: false,
            show_totals: false,
        },
    )
}

/// Renders a diff between `baseline` and `current` with [`RenderOptions`].
pub fn render_diff_with_options(
    baseline: &Report,
    current: &Report,
    findings: &[Finding],
    format: Format,
    options: RenderOptions,
) -> String {
    let (rows, summary) = diff_rows(baseline, current, options);
    let mut lines = match format {
        Format::Json => return render_with_options(current, findings, format, options),
        Format::Table => aligned(&headers(options.show_time), &rows),
        Format::Markdown => markdown_table(&headers(options.show_time), &rows),
    };
    let failed = errors(current);
    if !failed.is_empty() && format == Format::Markdown {
        lines.push(String::new());
    }
    lines.extend(failed);
    lines.push(String::new());
    lines.push(summary);
    let mut out = lines.join("\n");
    push_findings(&mut out, findings, format);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::*;

    #[test]
    fn groups_thousands() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000), "1,000");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(thousands(-1_234), "-1,234");
    }

    #[test]
    fn human_byte_units_use_binary_boundaries() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(1_023), "1,023 B");
        assert_eq!(human_size(1_024), "1.00 KiB");
        assert_eq!(human_size(1_048_575), "1.00 MiB");
        assert_eq!(human_size(1_048_576), "1.00 MiB");
        assert_eq!(human_size(1_216_390), "1.16 MiB");
        assert_eq!(human_size(-1_024), "-1.00 KiB");
    }

    #[test]
    fn human_units_only_change_byte_metrics() {
        assert_eq!(value(Metric::MemBytes, 1_048_576, true), "1.00 MiB");
        assert_eq!(value(Metric::WriteBytes, 1_048_576, true), "1.00 MiB");
        assert_eq!(value(Metric::Instructions, 1_048_576, true), "1,048,576");
        assert_eq!(value(Metric::Fee, 1_024, true), "1,024");
    }

    #[test]
    fn human_rendering_keeps_json_raw_and_formats_diffs() {
        let mut before_measurement = measurement("a", 1_000_000, 1);
        before_measurement.resources.mem_bytes = 1_000_000;
        let mut after_measurement = measurement("a", 1_500_000, 1);
        after_measurement.resources.mem_bytes = 1_216_390;
        let before = report(vec![before_measurement]);
        let after = report(vec![after_measurement]);
        let table = render_with_human_bytes(&after, &[], Format::Table, true);
        assert!(table.contains("1.16 MiB"), "{table}");
        assert!(table.contains("1,500,000 (0%)"), "{table}");

        let markdown = render_with_human_bytes(&after, &[], Format::Markdown, true);
        assert!(markdown.contains("1.16 MiB"), "{markdown}");
        assert_eq!(
            render_with_human_bytes(&after, &[], Format::Json, true),
            render(&after, &[], Format::Json)
        );

        let diff = render_diff_with_human_bytes(&before, &after, &[], Format::Markdown, true);
        assert!(diff.contains("976.56 KiB -> 1.16 MiB"), "{diff}");
    }

    #[test]
    fn table_shows_share_of_limit() {
        let r = report(vec![measurement("increment", 40_000_000, 5_000)]);
        let out = render(&r, &[], Format::Table);
        assert!(out.contains("increment"), "{out}");
        assert!(out.contains("40,000,000 (10%)"), "{out}");
        assert!(out.contains("5,000"), "{out}");
    }

    #[test]
    fn markdown_is_a_table() {
        let r = report(vec![measurement("a", 1, 1), measurement("b", 2, 2)]);
        let out = render(&r, &[], Format::Markdown);
        let lines: Vec<_> = out.lines().collect();
        assert!(lines[0].starts_with("| Call |"));
        assert!(lines[1].starts_with("|---|"));
        assert!(lines[2].starts_with("| a |"));
        assert!(lines[3].starts_with("| b |"));
    }

    #[test]
    fn markdown_escapes_pipes() {
        let r = report(vec![measurement("put | 4 KB", 1, 1)]);
        let out = render(&r, &[], Format::Markdown);
        assert!(out.contains("| put \\| 4 KB |"), "{out}");
        assert_eq!(markdown_cell("a\nb"), "a b");
    }

    #[test]
    fn errors_are_listed_under_the_table() {
        let mut m = measurement("boom", 1, 1);
        m.outcome = Outcome::Error {
            message: "Error(Contract, #1) with a long explanation".into(),
        };
        let r = report(vec![measurement("fine", 40_000_000, 5_000), m]);
        let out = render(&r, &[], Format::Table);
        assert!(out.contains("`boom` failed: Error(Contract, #1)"), "{out}");

        // The error did not widen any column: rows are no wider than the header.
        let lines: Vec<_> = out.lines().collect();
        let boom = lines.iter().find(|l| l.starts_with("boom")).unwrap();
        assert!(boom.ends_with('-'), "{out}");
        assert!(boom.len() <= lines[0].len(), "{out}");
        assert!(lines[1].len() <= lines[0].len(), "{out}");
    }

    #[test]
    fn markdown_lists_errors_under_the_table() {
        let mut m = measurement("boom", 1, 1);
        m.outcome = Outcome::Error {
            message: "trap".into(),
        };
        let out = render(&report(vec![m]), &[], Format::Markdown);
        assert!(out.contains("| boom | - | - |"), "{out}");
        assert!(out.contains("`boom` failed: trap"), "{out}");
    }

    #[test]
    fn changes_show_tenths_of_a_percent() {
        assert_eq!(change(Metric::Instructions, 7, 7, false), "7");
        assert_eq!(
            change(Metric::Instructions, 1_000, 1_003, false),
            "1,000 -> 1,003 (+0.3%)"
        );
        assert_eq!(
            change(Metric::Instructions, 1_000, 999, false),
            "1,000 -> 999 (-0.1%)"
        );
        assert_eq!(
            change(Metric::Instructions, 100_000, 99_999, false),
            "100,000 -> 99,999 (-0.0%)"
        );
        assert_eq!(change(Metric::Instructions, 0, 5, false), "0 -> 5 (new)");
    }

    #[test]
    fn diff_shows_regressions_improvements_and_added_and_removed_calls() {
        let base = report(vec![
            measurement("a", 1_000_000, 1_000),
            measurement("same", 5, 5),
            measurement("gone", 1, 1),
        ]);
        let now = report(vec![
            measurement("a", 1_100_000, 900),
            measurement("same", 5, 5),
            measurement("added", 2, 2),
        ]);
        let out = render_diff(&base, &now, &[], Format::Table);
        assert!(out.contains("1,000,000 -> 1,100,000 (+10.0%)"), "{out}");
        assert!(out.contains("1,000 -> 900 (-10.0%)"), "{out}");
        assert!(out.contains("added (new)"), "{out}");
        assert!(out.contains("gone (removed)"), "{out}");
        assert!(
            out.contains("1 changed, 1 unchanged, 1 new, 1 removed"),
            "{out}"
        );
        let lines: Vec<_> = out.lines().collect();
        assert!(lines[0].starts_with("Call"), "{out}");
        assert!(lines[1].starts_with("a "), "{out}");
    }

    #[test]
    fn diff_lists_failures_under_the_table() {
        let base = report(vec![measurement("boom", 1, 1)]);
        let mut m = measurement("boom", 1, 1);
        m.outcome = Outcome::Error {
            message: "trap".into(),
        };
        let out = render_diff(&base, &report(vec![m]), &[], Format::Markdown);
        assert!(out.contains("| boom | - | - |"), "{out}");
        assert!(out.contains("`boom` failed: trap"), "{out}");
        assert!(out.contains("0 changed, 0 unchanged"), "{out}");
    }

    #[test]
    fn markdown_diff_is_a_table_and_json_is_the_current_report() {
        let base = report(vec![measurement("a", 1, 1)]);
        let now = report(vec![measurement("a", 2, 1)]);
        let md = render_diff(&base, &now, &[], Format::Markdown);
        assert!(md.starts_with("| Call |"), "{md}");
        assert!(md.contains("| a | 1 -> 2 (+100.0%) |"), "{md}");
        assert_eq!(
            render_diff(&base, &now, &[], Format::Json),
            render(&now, &[], Format::Json)
        );
    }

    #[test]
    fn findings_alone_are_one_per_line() {
        let findings = [
            Finding {
                kind: FindingKind::Failure,
                message: "`a` grew".into(),
            },
            Finding {
                kind: FindingKind::Warning,
                message: "`b` is close".into(),
            },
        ];
        assert_eq!(
            render_findings(&findings, Format::Table),
            "FAIL: `a` grew\nwarning: `b` is close\n"
        );
        assert_eq!(
            render_findings(&findings, Format::Markdown),
            "- FAIL: `a` grew\n- warning: `b` is close\n"
        );
        assert_eq!(render_findings(&[], Format::Table), "");
    }

    #[test]
    fn json_round_trips() {
        let r = report(vec![measurement("a", 1, 1)]);
        let out = render(&r, &[], Format::Json);
        assert_eq!(serde_json::from_str::<Report>(&out).unwrap(), r);
    }

    #[test]
    fn sort_orders_table_and_markdown_rows_largest_first() {
        let r = report(vec![
            measurement("small", 100, 10),
            measurement("large", 9_000, 900),
            measurement("mid", 2_000, 200),
        ]);
        let table_out = render_sorted(&r, &[], Format::Table, false, Some(Metric::Instructions));
        let large_pos = table_out.find("large").unwrap();
        let mid_pos = table_out.find("mid").unwrap();
        let small_pos = table_out.find("small").unwrap();
        assert!(large_pos < mid_pos && mid_pos < small_pos, "{table_out}");

        let md_out = render_sorted(&r, &[], Format::Markdown, false, Some(Metric::Fee));
        let md_large = md_out.find("| large |").unwrap();
        let md_mid = md_out.find("| mid |").unwrap();
        let md_small = md_out.find("| small |").unwrap();
        assert!(md_large < md_mid && md_mid < md_small, "{md_out}");
    }

    #[test]
    fn sort_keeps_json_in_scenario_order() {
        let r = report(vec![
            measurement("first", 100, 10),
            measurement("second", 9_000, 900),
        ]);
        let json_out = render_sorted(&r, &[], Format::Json, false, Some(Metric::Instructions));
        let parsed = Report::from_json(&json_out).unwrap();
        assert_eq!(parsed.measurements[0].name, "first");
        assert_eq!(parsed.measurements[1].name, "second");
    }

    #[test]
    fn sort_orders_diff_rows_largest_first() {
        let base = report(vec![
            measurement("cheap", 100, 10),
            measurement("expensive", 5_000, 500),
        ]);
        let curr = report(vec![
            measurement("cheap", 200, 20),
            measurement("expensive", 8_000, 800),
        ]);
        let out = render_diff_sorted(&base, &curr, &[], Format::Table, false, Some(Metric::Fee));
        assert!(
            out.find("expensive").unwrap() < out.find("cheap").unwrap(),
            "{out}"
        );
    }

    #[test]
    fn time_column_is_hidden_by_default_and_shown_with_option() {
        let mut m = measurement("timed", 100, 10);
        m.elapsed_ms = 1_234;
        let r = report(vec![m]);

        let default_table = render(&r, &[], Format::Table);
        assert!(!default_table.contains("Time (ms)"), "{default_table}");

        let opts = RenderOptions {
            show_time: true,
            ..RenderOptions::default()
        };
        let timed_table = render_with_options(&r, &[], Format::Table, opts);
        assert!(timed_table.contains("Time (ms)"), "{timed_table}");
        assert!(timed_table.contains("1,234"), "{timed_table}");

        let timed_md = render_with_options(&r, &[], Format::Markdown, opts);
        assert!(timed_md.contains("| Time (ms) |"), "{timed_md}");
        assert!(timed_md.contains("| 1,234 |"), "{timed_md}");

        let json = render(&r, &[], Format::Json);
        assert!(json.contains("\"elapsed_ms\": 1234"), "{json}");

        let base = report(vec![measurement("timed", 100, 10)]);
        let diff = render_diff_with_options(&base, &r, &[], Format::Table, opts);
        assert!(diff.contains("Time (ms)"), "{diff}");
        assert!(diff.contains("1,234"), "{diff}");
        assert!(diff.contains("0 changed, 1 unchanged"), "{diff}");
    }

    #[test]
    fn totals_row_only_appears_with_option_and_excludes_failed_calls() {
        let mut failed = measurement("broken", 999, 999);
        failed.outcome = Outcome::Error {
            message: "trapped".into(),
        };
        let r = report(vec![
            measurement("a", 1_000, 100),
            failed,
            measurement("b", 2_500, 250),
        ]);

        let without = render(&r, &[], Format::Table);
        assert!(!without.contains("total"), "{without}");

        let opts = RenderOptions {
            show_totals: true,
            ..RenderOptions::default()
        };
        let table_out = render_with_options(&r, &[], Format::Table, opts);
        assert!(table_out.contains("total"), "{table_out}");
        assert!(table_out.contains("3,500"), "{table_out}");
        assert!(table_out.contains("350"), "{table_out}");
        assert!(
            table_out.contains("Note: total excludes 1 failed call."),
            "{table_out}"
        );

        let md_out = render_with_options(&r, &[], Format::Markdown, opts);
        assert!(md_out.contains("| total |"), "{md_out}");
        assert!(md_out.contains("| 3,500 |"), "{md_out}");
        assert!(
            md_out.contains("Note: total excludes 1 failed call."),
            "{md_out}"
        );
    }

    #[test]
    fn totals_row_does_not_overflow_i64() {
        let half = i64::MAX / 2;
        let r = report(vec![
            measurement("one", half, half),
            measurement("two", half, half),
            measurement("three", half, half),
        ]);
        let opts = RenderOptions {
            show_totals: true,
            ..RenderOptions::default()
        };
        let out = render_with_options(&r, &[], Format::Table, opts);
        let expected = thousands_i128(i128::from(half) * 3);
        assert!(out.contains(&expected), "{out}");
    }
}
