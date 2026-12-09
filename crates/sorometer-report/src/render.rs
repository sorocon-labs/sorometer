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

fn human_size(n: i64) -> String {
    const UNITS: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    let magnitude = n.unsigned_abs();
    if magnitude < 1024 {
        return format!("{} B", thousands(n));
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
    if human_bytes
        && matches!(
            metric,
            Metric::MemBytes | Metric::ReadBytes | Metric::WriteBytes | Metric::EventsBytes
        )
    {
        human_size(n)
    } else {
        thousands(n)
    }
}

/// A value with its share of the network limit, like "1,234 (3%)".
fn cell(report: &Report, metric: Metric, n: i64, human_bytes: bool) -> String {
    match metric.limit(&report.limits) {
        Some(limit) if limit > 0 => {
            format!(
                "{} ({}%)",
                value(metric, n, human_bytes),
                i128::from(n) * 100 / i128::from(limit)
            )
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

fn rows(report: &Report, human_bytes: bool, sort_by: Option<Metric>) -> Vec<Vec<String>> {
    ordered_measurements(report, sort_by)
        .into_iter()
        .map(|m| {
            let mut row = vec![m.name.clone()];
            match &m.outcome {
                Outcome::Ok => {
                    row.extend(
                        COLUMNS
                            .iter()
                            .map(|&c| cell(report, c, c.value(m), human_bytes)),
                    );
                }
                // The message goes under the table, so a long error does not
                // widen every column.
                Outcome::Error { .. } => {
                    row.extend(std::iter::repeat_n("-".to_string(), COLUMNS.len()));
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

fn headers() -> Vec<String> {
    let mut h = vec!["Call".to_string()];
    h.extend(COLUMNS.iter().map(|&c| header(c).to_string()));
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

fn totals_row(report: &Report, human_bytes: bool) -> (Vec<String>, usize) {
    let mut sums = [0_i128; COLUMNS.len()];
    let mut failed = 0usize;
    for m in &report.measurements {
        match m.outcome {
            Outcome::Ok => {
                for (slot, &c) in sums.iter_mut().zip(COLUMNS.iter()) {
                    *slot += i128::from(c.value(m));
                }
            }
            Outcome::Error { .. } => failed += 1,
        }
    }
    let mut row = vec!["total".to_string()];
    row.extend(
        COLUMNS
            .iter()
            .zip(sums.iter())
            .map(|(&c, &sum)| value_i128(c, sum, human_bytes)),
    );
    (row, failed)
}

fn failed_totals_note(failed: usize) -> String {
    let noun = if failed == 1 { "call" } else { "calls" };
    format!("Total excludes {failed} failed {noun}.")
}

fn table(report: &Report, human_bytes: bool, sort_by: Option<Metric>, totals: bool) -> String {
    let mut table_rows = rows(report, human_bytes, sort_by);
    let mut excluded_failed = 0usize;
    if totals {
        let (total_row, failed) = totals_row(report, human_bytes);
        table_rows.push(total_row);
        excluded_failed = failed;
    }
    let mut out = aligned(&headers(), &table_rows);
    out.extend(errors(report));
    if excluded_failed > 0 {
        out.push(failed_totals_note(excluded_failed));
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

fn markdown(report: &Report, human_bytes: bool, sort_by: Option<Metric>, totals: bool) -> String {
    let mut table_rows = rows(report, human_bytes, sort_by);
    let mut excluded_failed = 0usize;
    if totals {
        let (total_row, failed) = totals_row(report, human_bytes);
        table_rows.push(total_row);
        excluded_failed = failed;
    }
    let mut out = markdown_table(&headers(), &table_rows);
    let failed = errors(report);
    if !failed.is_empty() {
        out.push(String::new());
        out.extend(failed);
    }
    if excluded_failed > 0 {
        out.push(String::new());
        out.push(failed_totals_note(excluded_failed));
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
    render_with_options(report, findings, format, human_bytes, sort_by, false)
}

/// Renders a report with optional human-readable byte units, sorting, and a `total` row.
/// JSON output always retains scenario order and raw numeric values without a synthetic total row.
pub fn render_with_options(
    report: &Report,
    findings: &[Finding],
    format: Format,
    human_bytes: bool,
    sort_by: Option<Metric>,
    totals: bool,
) -> String {
    let mut out = match format {
        Format::Json => {
            return serde_json::to_string_pretty(report).expect("reports always serialize")
        }
        Format::Table => table(report, human_bytes, sort_by, totals),
        Format::Markdown => markdown(report, human_bytes, sort_by, totals),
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
    human_bytes: bool,
    sort_by: Option<Metric>,
) -> (Vec<Vec<String>>, String) {
    let blank = || std::iter::repeat_n("-".to_string(), COLUMNS.len());
    let values = |m| {
        COLUMNS
            .iter()
            .map(move |&c| value(c, c.value(m), human_bytes))
    };
    let (mut changed, mut unchanged, mut added, mut removed) = (0, 0, 0, 0);
    let mut rows = Vec::new();
    for m in ordered_measurements(current, sort_by) {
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
                        .map(|&c| change(c, c.value(before), c.value(m), human_bytes)),
                );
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
    let (rows, summary) = diff_rows(baseline, current, human_bytes, sort_by);
    let mut lines = match format {
        Format::Json => return render_with_human_bytes(current, findings, format, human_bytes),
        Format::Table => aligned(&headers(), &rows),
        Format::Markdown => markdown_table(&headers(), &rows),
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
    fn totals_row_only_appears_when_enabled() {
        let r = report(vec![
            measurement("approve", 1_000, 100),
            measurement("deposit", 2_000, 250),
        ]);
        let default_table = render(&r, &[], Format::Table);
        assert!(
            !default_table.lines().any(|l| l.starts_with("total")),
            "{default_table}"
        );

        let with_totals = render_with_options(&r, &[], Format::Table, false, None, true);
        let total_line = with_totals
            .lines()
            .find(|l| l.starts_with("total"))
            .expect("total row present");
        assert!(total_line.contains("3,000"), "{total_line}");
        assert!(total_line.contains("350"), "{total_line}");

        let md = render_with_options(&r, &[], Format::Markdown, false, None, true);
        assert!(md.contains("| total | 3,000 |"), "{md}");
        assert!(md.contains("| 350 |"), "{md}");
    }

    #[test]
    fn totals_excludes_failed_calls_and_notes_count() {
        let mut failed = measurement("withdraw", 9_999, 999);
        failed.outcome = Outcome::Error {
            message: "trap".into(),
        };
        let r = report(vec![measurement("deposit", 1_500, 200), failed]);
        let table_out = render_with_options(&r, &[], Format::Table, false, None, true);
        let total_line = table_out
            .lines()
            .find(|l| l.starts_with("total"))
            .expect("total row");
        assert!(total_line.contains("1,500"), "{total_line}");
        assert!(total_line.contains("200"), "{total_line}");
        assert!(
            table_out.contains("Total excludes 1 failed call."),
            "{table_out}"
        );

        let md_out = render_with_options(&r, &[], Format::Markdown, false, None, true);
        assert!(md_out.contains("Total excludes 1 failed call."), "{md_out}");
    }

    #[test]
    fn totals_uses_i128_without_overflowing_i64() {
        let r = report(vec![
            measurement("a", i64::MAX, i64::MAX),
            measurement("b", 1, 1),
        ]);
        let expected = thousands_i128(i128::from(i64::MAX) + 1);
        let out = render_with_options(&r, &[], Format::Table, false, None, true);
        let total_line = out
            .lines()
            .find(|l| l.starts_with("total"))
            .expect("total row");
        assert!(total_line.contains(&expected), "{total_line}");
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
}
