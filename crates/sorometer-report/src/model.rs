use serde::{Deserialize, Serialize};
use thiserror::Error;

// === Types

/// Resources one contract invocation used, as metered by the Soroban host.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resources {
    pub instructions: i64,
    pub mem_bytes: i64,
    pub disk_read_entries: u32,
    pub memory_read_entries: u32,
    pub write_entries: u32,
    pub disk_read_bytes: u32,
    pub write_bytes: u32,
    pub contract_events_size_bytes: u32,
    pub persistent_rent_ledger_bytes: i64,
    pub temporary_rent_ledger_bytes: i64,
}

/// Estimated fee for those resources, in stroops, from the fee schedule
/// snapshot built into soroban-sdk.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fee {
    pub total: i64,
    pub instructions: i64,
    pub disk_read_entries: i64,
    pub write_entries: i64,
    pub disk_read_bytes: i64,
    pub write_bytes: i64,
    pub contract_events: i64,
    pub persistent_entry_rent: i64,
    pub temporary_entry_rent: i64,
}

/// Per-transaction network limits the measurements are compared with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// Where the numbers come from, for example "Stellar Mainnet snapshot in
    /// soroban-sdk 30.0.0". Baselines with a different source get a warning.
    pub source: String,
    pub instructions: i64,
    pub mem_bytes: i64,
    pub disk_read_entries: u32,
    pub write_entries: u32,
    pub ledger_entries: u32,
    pub disk_read_bytes: u32,
    pub write_bytes: u32,
    pub contract_events_size_bytes: u32,
}

/// Why a custom limits TOML file could not be read.
#[derive(Debug, Error)]
pub enum LimitsError {
    #[error("limits file: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("limits file: `{field}` must not be negative (got {value})")]
    NegativeLimit { field: &'static str, value: i64 },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLimits {
    source: Option<String>,
    instructions: i64,
    mem_bytes: i64,
    disk_read_entries: u32,
    write_entries: u32,
    ledger_entries: u32,
    disk_read_bytes: u32,
    write_bytes: u32,
    contract_events_size_bytes: u32,
}

impl Limits {
    /// Parses a TOML file listing per-transaction limits. If `source` is
    /// omitted or blank, `default_source` is recorded on the returned `Limits`.
    pub fn parse(text: &str, default_source: &str) -> Result<Limits, LimitsError> {
        let raw: RawLimits = toml::from_str(text)?;
        if raw.instructions < 0 {
            return Err(LimitsError::NegativeLimit {
                field: "instructions",
                value: raw.instructions,
            });
        }
        if raw.mem_bytes < 0 {
            return Err(LimitsError::NegativeLimit {
                field: "mem_bytes",
                value: raw.mem_bytes,
            });
        }
        let source = raw
            .source
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| default_source.to_string());
        Ok(Limits {
            source,
            instructions: raw.instructions,
            mem_bytes: raw.mem_bytes,
            disk_read_entries: raw.disk_read_entries,
            write_entries: raw.write_entries,
            ledger_entries: raw.ledger_entries,
            disk_read_bytes: raw.disk_read_bytes,
            write_bytes: raw.write_bytes,
            contract_events_size_bytes: raw.contract_events_size_bytes,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    Ok,
    Error { message: String },
}

/// One measured call from a scenario.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Measurement {
    /// The call's name in the scenario; unique within a report.
    pub name: String,
    pub contract: String,
    pub function: String,
    pub outcome: Outcome,
    pub resources: Resources,
    pub fee: Fee,
    /// Wall-clock duration of the measured invocation, in milliseconds.
    /// Informational only: excluded from `METRICS`, budgets and baselines.
    #[serde(default)]
    pub elapsed_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Format version of this file.
    pub version: u32,
    pub limits: Limits,
    pub measurements: Vec<Measurement>,
}

/// Why a JSON report could not be read. Messages start with a verb so
/// callers can put the file name in front.
#[derive(Debug, Error)]
pub enum ReportError {
    #[error("is not a sorometer report: {0}")]
    Json(#[from] serde_json::Error),
    #[error(
        "was written by a newer sorometer (report format {found}); this one reads up to format {supported}, so upgrade sorometer or write the report again"
    )]
    NewerFormat { found: u32, supported: u32 },
}

impl Report {
    pub const VERSION: u32 = 1;

    /// Parses a report written by `sorometer run -o`. Formats newer than
    /// [`Report::VERSION`] are refused: they may parse with fields ignored
    /// and compare wrongly.
    pub fn from_json(text: &str) -> Result<Report, ReportError> {
        // Read the version on its own first, since a newer format may not
        // fit these structs at all.
        #[derive(Deserialize)]
        struct Header {
            version: u32,
        }
        let header: Header = serde_json::from_str(text)?;
        if header.version > Report::VERSION {
            return Err(ReportError::NewerFormat {
                found: header.version,
                supported: Report::VERSION,
            });
        }
        Ok(serde_json::from_str(text)?)
    }

    pub fn get(&self, name: &str) -> Option<&Measurement> {
        self.measurements.iter().find(|m| m.name == name)
    }
}

// === Metrics

/// A metric that budgets and baselines can refer to by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    Instructions,
    MemBytes,
    ReadEntries,
    WriteEntries,
    LedgerEntries,
    ReadBytes,
    WriteBytes,
    EventsBytes,
    Fee,
}

pub const METRICS: [Metric; 9] = [
    Metric::Instructions,
    Metric::MemBytes,
    Metric::ReadEntries,
    Metric::WriteEntries,
    Metric::LedgerEntries,
    Metric::ReadBytes,
    Metric::WriteBytes,
    Metric::EventsBytes,
    Metric::Fee,
];

impl Metric {
    pub fn name(self) -> &'static str {
        match self {
            Metric::Instructions => "instructions",
            Metric::MemBytes => "mem_bytes",
            Metric::ReadEntries => "read_entries",
            Metric::WriteEntries => "write_entries",
            Metric::LedgerEntries => "ledger_entries",
            Metric::ReadBytes => "read_bytes",
            Metric::WriteBytes => "write_bytes",
            Metric::EventsBytes => "events_bytes",
            Metric::Fee => "fee",
        }
    }

    pub fn from_name(name: &str) -> Option<Metric> {
        METRICS.into_iter().find(|m| m.name() == name)
    }

    pub fn value(self, m: &Measurement) -> i64 {
        let r = &m.resources;
        match self {
            Metric::Instructions => r.instructions,
            Metric::MemBytes => r.mem_bytes,
            // Disk reads are what the network charges for; in-memory reads
            // still count towards the footprint, so ledger_entries has both.
            Metric::ReadEntries => r.disk_read_entries as i64,
            Metric::WriteEntries => r.write_entries as i64,
            Metric::LedgerEntries => {
                r.disk_read_entries as i64 + r.memory_read_entries as i64 + r.write_entries as i64
            }
            Metric::ReadBytes => r.disk_read_bytes as i64,
            Metric::WriteBytes => r.write_bytes as i64,
            Metric::EventsBytes => r.contract_events_size_bytes as i64,
            Metric::Fee => m.fee.total,
        }
    }

    /// The network limit for this metric, if there is one. Fees have none.
    pub fn limit(self, l: &Limits) -> Option<i64> {
        match self {
            Metric::Instructions => Some(l.instructions),
            Metric::MemBytes => Some(l.mem_bytes),
            Metric::ReadEntries => Some(l.disk_read_entries as i64),
            Metric::WriteEntries => Some(l.write_entries as i64),
            Metric::LedgerEntries => Some(l.ledger_entries as i64),
            Metric::ReadBytes => Some(l.disk_read_bytes as i64),
            Metric::WriteBytes => Some(l.write_bytes as i64),
            Metric::EventsBytes => Some(l.contract_events_size_bytes as i64),
            Metric::Fee => None,
        }
    }
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    pub fn limits() -> Limits {
        Limits {
            source: "test".into(),
            instructions: 400_000_000,
            mem_bytes: 41_943_040,
            disk_read_entries: 200,
            write_entries: 200,
            ledger_entries: 400,
            disk_read_bytes: 200_000,
            write_bytes: 132_096,
            contract_events_size_bytes: 16_384,
        }
    }

    pub fn measurement(name: &str, instructions: i64, fee: i64) -> Measurement {
        Measurement {
            name: name.into(),
            contract: "counter".into(),
            function: "increment".into(),
            outcome: Outcome::Ok,
            resources: Resources {
                instructions,
                mem_bytes: 1_000_000,
                disk_read_entries: 0,
                memory_read_entries: 2,
                write_entries: 1,
                disk_read_bytes: 0,
                write_bytes: 120,
                contract_events_size_bytes: 0,
                persistent_rent_ledger_bytes: 0,
                temporary_rent_ledger_bytes: 0,
            },
            fee: Fee {
                total: fee,
                ..Fee::default()
            },
            elapsed_ms: 0,
        }
    }

    pub fn report(measurements: Vec<Measurement>) -> Report {
        Report {
            version: Report::VERSION,
            limits: limits(),
            measurements,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    #[test]
    fn metric_names_round_trip() {
        for m in METRICS {
            assert_eq!(Metric::from_name(m.name()), Some(m));
        }
        assert_eq!(Metric::from_name("gas"), None);
    }

    #[test]
    fn ledger_entries_counts_reads_and_writes() {
        let m = measurement("a", 1, 1);
        assert_eq!(Metric::LedgerEntries.value(&m), 3);
    }

    #[test]
    fn report_round_trips_through_json() {
        let r = report(vec![measurement("a", 10, 20)]);
        let json = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<Report>(&json).unwrap(), r);
        assert_eq!(Report::from_json(&json).unwrap(), r);
    }

    #[test]
    fn newer_formats_are_refused() {
        let mut r = report(vec![measurement("a", 10, 20)]);
        r.version = Report::VERSION + 1;
        let json = serde_json::to_string(&r).unwrap();
        let err = Report::from_json(&json).unwrap_err().to_string();
        assert!(
            err.contains(&format!(
                "newer sorometer (report format {})",
                Report::VERSION + 1
            )),
            "{err}"
        );

        // Refused before the body is read, even if it no longer fits.
        let reshaped = format!(r#"{{"version": {}, "calls": []}}"#, Report::VERSION + 1);
        assert!(matches!(
            Report::from_json(&reshaped),
            Err(ReportError::NewerFormat { .. })
        ));
    }

    #[test]
    fn older_reports_without_elapsed_ms_still_load() {
        let legacy = serde_json::json!({
            "version": 1,
            "limits": limits(),
            "measurements": [{
                "name": "a",
                "contract": "counter",
                "function": "increment",
                "outcome": { "status": "ok" },
                "resources": Resources::default(),
                "fee": Fee::default(),
            }]
        })
        .to_string();
        let parsed = Report::from_json(&legacy).unwrap();
        assert_eq!(parsed.measurements[0].elapsed_ms, 0);
    }

    #[test]
    fn other_json_is_not_a_report() {
        let err = Report::from_json(r#"{"name": "x"}"#)
            .unwrap_err()
            .to_string();
        assert!(err.starts_with("is not a sorometer report"), "{err}");
    }

    #[test]
    fn limits_parse_accepts_explicit_and_default_source() {
        let toml = r#"
instructions = 100_000_000
mem_bytes = 20_000_000
disk_read_entries = 100
write_entries = 50
ledger_entries = 150
disk_read_bytes = 100_000
write_bytes = 64_000
contract_events_size_bytes = 8_192
"#;
        let defaulted = Limits::parse(toml, "testnet.toml").unwrap();
        assert_eq!(defaulted.source, "testnet.toml");
        assert_eq!(defaulted.instructions, 100_000_000);
        assert_eq!(defaulted.mem_bytes, 20_000_000);
        assert_eq!(defaulted.write_entries, 50);

        let with_source = format!("source = \"Stellar Testnet\"\n{toml}");
        let named = Limits::parse(&with_source, "testnet.toml").unwrap();
        assert_eq!(named.source, "Stellar Testnet");
    }

    #[test]
    fn limits_parse_rejects_unknown_fields_and_negative_values() {
        let valid = r#"
instructions = 100
mem_bytes = 100
disk_read_entries = 10
write_entries = 10
ledger_entries = 20
disk_read_bytes = 100
write_bytes = 100
contract_events_size_bytes = 100
"#;
        let unknown = format!("{valid}extra_field = 1\n");
        assert!(Limits::parse(&unknown, "limits.toml").is_err());

        let neg_insns = valid.replace("instructions = 100", "instructions = -1");
        let err = Limits::parse(&neg_insns, "limits.toml")
            .unwrap_err()
            .to_string();
        assert!(err.contains("instructions"), "{err}");

        let neg_mem = valid.replace("mem_bytes = 100", "mem_bytes = -5");
        let err = Limits::parse(&neg_mem, "limits.toml")
            .unwrap_err()
            .to_string();
        assert!(err.contains("mem_bytes"), "{err}");
    }
}
