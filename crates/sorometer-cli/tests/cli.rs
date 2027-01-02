//! Runs the `sorometer` binary end to end on scenarios that need no WASM
//! (the Stellar Asset Contract is built into the host).

use std::{fs, path::PathBuf, process::Command};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_sorometer"))
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::create_dir_all(&dir).unwrap();
    dir
}

const TRANSFER: &str = r#"
accounts = ["alice", "bob"]

[[tokens]]
name = "usdc"
admin = "alice"
mint = { alice = 1_000_000 }

[[calls]]
name = "transfer"
contract = "usdc"
function = "transfer"
args = ["@alice", "@bob", "i128:100"]
"#;

#[test]
fn version_names_the_soroban_sdk() {
    let out = bin().arg("--version").output().unwrap();
    assert!(out.status.success());
    let sdk = sorometer_core::SOROBAN_SDK_VERSION;
    assert_ne!(sdk, "unknown", "Cargo.lock was not found at build time");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!(
            "sorometer {} (soroban-sdk {sdk})\n",
            env!("CARGO_PKG_VERSION")
        )
    );
}

#[test]
fn run_prints_a_table_and_writes_json() {
    let dir = scratch("run");
    let config = dir.join("sorometer.toml");
    let report = dir.join("report.json");
    fs::write(&config, TRANSFER).unwrap();

    let out = bin()
        .args(["run", "-c"])
        .arg(&config)
        .arg("-o")
        .arg(&report)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("transfer"), "{stdout}");
    let json = fs::read_to_string(&report).unwrap();
    assert!(json.contains("\"instructions\""), "{json}");
    assert!(json.contains("\"elapsed_ms\""), "{json}");
}

#[test]
fn time_flag_shows_elapsed_column_only_when_requested() {
    let dir = scratch("time-flag");
    let config = dir.join("sorometer.toml");
    let report = dir.join("report.json");
    fs::write(&config, TRANSFER).unwrap();

    let default_out = bin()
        .args(["run", "-c"])
        .arg(&config)
        .args(["-o"])
        .arg(&report)
        .output()
        .unwrap();
    let default_stdout = String::from_utf8_lossy(&default_out.stdout);
    assert!(default_out.status.success(), "{default_stdout}");
    assert!(!default_stdout.contains("Time (ms)"), "{default_stdout}");

    for format in ["table", "markdown"] {
        let out = bin()
            .args(["run", "-c"])
            .arg(&config)
            .args(["--time", "--format", format])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{stdout}");
        assert!(stdout.contains("Time (ms)"), "{stdout}");
    }

    let cmp = bin()
        .arg("compare")
        .arg(&report)
        .arg(&report)
        .arg("--time")
        .output()
        .unwrap();
    let cmp_stdout = String::from_utf8_lossy(&cmp.stdout);
    assert!(cmp.status.success(), "{cmp_stdout}");
    assert!(cmp_stdout.contains("Time (ms)"), "{cmp_stdout}");
}

#[test]
fn human_flag_formats_table_and_markdown_but_keeps_json_raw() {
    let dir = scratch("human");
    let config = dir.join("sorometer.toml");
    fs::write(&config, TRANSFER).unwrap();

    for format in ["table", "markdown"] {
        let out = bin()
            .args(["run", "-c"])
            .arg(&config)
            .args(["--human", "--format", format])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{stdout}");
        assert!(stdout.contains("KiB"), "{stdout}");
    }

    let out = bin()
        .args(["run", "-c"])
        .arg(&config)
        .args(["--human", "--format", "json"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(stdout.contains("\"mem_bytes\":"), "{stdout}");
    assert!(!stdout.contains("KiB"), "{stdout}");
}

#[test]
fn budget_overrun_exits_1() {
    let dir = scratch("budget");
    let config = dir.join("sorometer.toml");
    let budget = dir.join("budget.toml");
    fs::write(&config, TRANSFER).unwrap();
    fs::write(&budget, "[calls.transfer]\ninstructions = 1\n").unwrap();

    let out = bin()
        .args(["run", "-c"])
        .arg(&config)
        .arg("--budget")
        .arg(&budget)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("over its budget of 1"));
    // stdout is a pipe here, so the FAIL line has no colour codes.
    assert!(!stdout.contains('\x1b'), "{stdout:?}");
}

/// Runs `sorometer` with `args`, returning its exit code, stdout and stderr.
fn output_of(args: &[&str]) -> (Option<i32>, String, String) {
    let out = bin().args(args).output().unwrap();
    (
        out.status.code(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

#[test]
fn deny_warnings_fails_a_run_only_when_there_are_warnings() {
    let dir = scratch("deny-warnings-run");
    let config = dir.join("sorometer.toml");
    let budget = dir.join("budget.toml");
    fs::write(&config, TRANSFER).unwrap();
    // A budget for a call that does not run gives exactly one warning.
    fs::write(&budget, "[calls.gone]\nfee = 1\n").unwrap();
    let run = ["run", "-c", config.to_str().unwrap()];
    let warned = [&run[..], &["--budget", budget.to_str().unwrap()]].concat();

    let (code, stdout, _) = output_of(&[&run[..], &["--deny-warnings"]].concat());
    assert_eq!(code, Some(0), "{stdout}");
    assert!(!stdout.contains("treated as failures"), "{stdout}");

    let (code, stdout, _) = output_of(&warned);
    assert_eq!(code, Some(0), "{stdout}");
    assert!(!stdout.contains("treated as failures"), "{stdout}");

    let (code, stdout, _) = output_of(&[&warned[..], &["--deny-warnings"]].concat());
    assert_eq!(code, Some(1), "{stdout}");
    assert!(
        stdout.ends_with("\n1 warning treated as failures (--deny-warnings)\n"),
        "{stdout}"
    );
}

#[test]
fn deny_warnings_works_on_compare_and_keeps_json_parseable() {
    let dir = scratch("deny-warnings-compare");
    let config = dir.join("sorometer.toml");
    let budget = dir.join("budget.toml");
    let report = dir.join("report.json");
    fs::write(&config, TRANSFER).unwrap();
    fs::write(&budget, "[calls.gone]\nfee = 1\n").unwrap();
    let report = report.to_str().unwrap();
    let (code, ..) = output_of(&["run", "-c", config.to_str().unwrap(), "-o", report]);
    assert_eq!(code, Some(0));

    let clean = ["compare", report, report, "--deny-warnings"];
    let warned = [&clean[..], &["--budget", budget.to_str().unwrap()]].concat();
    assert_eq!(output_of(&clean).0, Some(0));

    let (code, stdout, _) = output_of(&warned);
    assert_eq!(code, Some(1), "{stdout}");
    assert!(stdout.contains("1 warning treated as failures"), "{stdout}");

    let (code, stdout, stderr) = output_of(&[&warned[..], &["--format", "json"]].concat());
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stdout.trim_end().ends_with('}'), "{stdout}");
    assert!(stderr.contains("1 warning treated as failures"), "{stderr}");
}

#[test]
fn compare_applies_budget_and_exits_1_on_overrun() {
    let dir = scratch("compare-budget");
    let config = dir.join("sorometer.toml");
    let report = dir.join("report.json");
    let budget = dir.join("budget.toml");
    fs::write(&config, TRANSFER).unwrap();
    fs::write(&budget, "[calls.transfer]\ninstructions = 1\n").unwrap();

    let run = bin()
        .args(["run", "-c"])
        .arg(&config)
        .arg("-o")
        .arg(&report)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );

    let out = bin()
        .arg("compare")
        .arg(&report)
        .arg(&report)
        .arg("--budget")
        .arg(&budget)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("over its budget of 1"));
}

#[test]
fn quiet_prints_only_findings() {
    let dir = scratch("quiet");
    let config = dir.join("sorometer.toml");
    let budget = dir.join("budget.toml");
    fs::write(&config, TRANSFER).unwrap();
    fs::write(&budget, "[calls.transfer]\ninstructions = 1\n").unwrap();
    let run = |extra: &[&str]| {
        bin()
            .args(["run", "-c"])
            .arg(&config)
            .args(extra)
            .output()
            .unwrap()
    };

    // A failing check: the finding and nothing else, exit code kept.
    for format in ["table", "markdown"] {
        let out = run(&[
            "--quiet",
            "--format",
            format,
            "--budget",
            budget.to_str().unwrap(),
        ]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(1), "{stdout}");
        assert!(stdout.contains("FAIL:"), "{stdout}");
        assert!(stdout.contains("over its budget of 1"), "{stdout}");
        assert!(!stdout.contains("CPU instructions"), "{stdout}");
        assert!(
            stdout
                .lines()
                .all(|l| l.contains("FAIL:") || l.contains("warning:")),
            "{stdout}"
        );
    }

    // Clean: nothing at all.
    let out = run(&["-q"]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");

    // JSON ignores --quiet.
    let out = run(&["--quiet", "--format", "json"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("\"measurements\""));
}

#[test]
fn bad_scenario_exits_2_with_the_reason() {
    let dir = scratch("bad");
    let config = dir.join("sorometer.toml");
    fs::write(&config, TRANSFER.replace("i128:100", "i128:lots")).unwrap();

    let out = bin().args(["run", "-c"]).arg(&config).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not a valid i128"));
}

#[test]
fn baseline_from_a_newer_sorometer_exits_2() {
    let dir = scratch("newer-baseline");
    let config = dir.join("sorometer.toml");
    let current = dir.join("current.json");
    let newer = dir.join("newer.json");
    fs::write(&config, TRANSFER).unwrap();
    assert!(bin()
        .args(["run", "-c"])
        .arg(&config)
        .arg("-o")
        .arg(&current)
        .status()
        .unwrap()
        .success());
    let json = fs::read_to_string(&current).unwrap();
    fs::write(
        &newer,
        json.replacen("\"version\": 1", "\"version\": 99", 1),
    )
    .unwrap();

    let out = bin()
        .arg("compare")
        .arg(&newer)
        .arg(&current)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.contains("newer.json was written by a newer sorometer (report format 99)"),
        "{stderr}"
    );
}

#[test]
fn compare_shows_each_call_against_the_baseline() {
    let dir = scratch("compare");
    let (base_config, pr_config) = (dir.join("base.toml"), dir.join("pr.toml"));
    let (base, pr) = (dir.join("base.json"), dir.join("pr.json"));
    fs::write(&base_config, TRANSFER).unwrap();
    let balance = "\n[[calls]]\nname = \"balance\"\ncontract = \"usdc\"\nfunction = \"balance\"\nargs = [\"@bob\"]\n";
    fs::write(&pr_config, format!("{TRANSFER}{balance}")).unwrap();
    for (config, report) in [(&base_config, &base), (&pr_config, &pr)] {
        assert!(bin()
            .args(["run", "-c"])
            .arg(config)
            .arg("-o")
            .arg(report)
            .status()
            .unwrap()
            .success());
    }

    let out = bin().arg("compare").arg(&base).arg(&pr).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(stdout.contains("balance (new)"), "{stdout}");
    assert!(
        stdout.contains("0 changed, 1 unchanged, 1 new, 0 removed"),
        "{stdout}"
    );
    assert!(stdout.contains("`balance` is new"), "{stdout}");
}

#[test]
fn init_refuses_to_overwrite() {
    let dir = scratch("init");
    let config = dir.join("sorometer.toml");
    let _ = fs::remove_file(&config);
    assert!(bin().arg("init").arg(&config).status().unwrap().success());
    let again = bin().arg("init").arg(&config).output().unwrap();
    assert_eq!(again.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&again.stderr).contains("--force"));
}

#[test]
fn warn_at_outside_1_to_100_exits_2() {
    let dir = scratch("warn-at");
    let config = dir.join("sorometer.toml");
    fs::write(&config, TRANSFER).unwrap();
    for bad in ["0", "101"] {
        let out = bin()
            .args(["run", "-c"])
            .arg(&config)
            .args(["--warn-at", bad])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "--warn-at {bad}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("1..=100"),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let ok = bin()
        .args(["run", "-c"])
        .arg(&config)
        .args(["--warn-at", "100"])
        .status()
        .unwrap();
    assert!(ok.success());
}

#[test]
fn run_finds_config_in_parent_directories() {
    let root = scratch("parent-config");
    let subdirectory = root.join("contracts").join("token");
    fs::create_dir_all(&subdirectory).unwrap();
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::write(root.join("sorometer.toml"), TRANSFER).unwrap();

    let out = bin()
        .arg("run")
        .current_dir(&subdirectory)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.contains("Using scenario file"));
    assert!(stderr.contains("sorometer.toml"));
}

#[test]
fn run_lists_searched_directories_when_config_is_missing() {
    let root = scratch("missing-parent-config");
    let subdirectory = root.join("contracts").join("token");
    fs::create_dir_all(&subdirectory).unwrap();
    fs::create_dir_all(root.join(".git")).unwrap();

    let out = bin()
        .arg("run")
        .current_dir(&subdirectory)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr.contains("searched directories"));
    assert!(stderr.contains(&subdirectory.display().to_string()));
    assert!(stderr.contains(&root.display().to_string()));
}

#[test]
fn unused_names_warn_on_stderr_without_failing() {
    let dir = scratch("unused-names");
    let config = dir.join("sorometer.toml");
    let unused = TRANSFER.replace("\"bob\"]", "\"bob\", \"carol\"]");
    fs::write(&config, unused).unwrap();

    let out = bin()
        .args(["run", "--format", "json", "-c"])
        .arg(&config)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert_eq!(
        stderr,
        "warning: account `carol` is defined but nothing in the scenario uses it\n"
    );
    assert!(!stdout.contains("carol"), "{stdout}");
}

#[test]
fn example_and_starter_scenarios_have_no_unused_names() {
    let example = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/sorometer.toml");
    let starter = scratch("starter").join("sorometer.toml");
    assert!(bin()
        .args(["init", "--force"])
        .arg(&starter)
        .status()
        .unwrap()
        .success());

    for path in [example, starter] {
        let scenario = sorometer_core::Scenario::load(&path).unwrap();
        assert!(scenario.warnings().is_empty(), "{}", path.display());
    }
}

#[test]
fn custom_limits_file_is_used_for_checks_percentages_and_report() {
    let dir = scratch("custom-limits");
    let config = dir.join("sorometer.toml");
    let tight = dir.join("tight-limits.toml");
    let generous = dir.join("generous-limits.toml");
    let report_path = dir.join("report.json");
    fs::write(&config, TRANSFER).unwrap();

    fs::write(
        &tight,
        r#"
source = "Custom tight limits"
instructions = 100
mem_bytes = 41_943_040
disk_read_entries = 200
write_entries = 200
ledger_entries = 400
disk_read_bytes = 200_000
write_bytes = 132_096
contract_events_size_bytes = 16_384
"#,
    )
    .unwrap();

    let out = bin()
        .args(["run", "-c"])
        .arg(&config)
        .args(["--limits"])
        .arg(&tight)
        .args(["-o"])
        .arg(&report_path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("over the network limit of 100"), "{stdout}");
    assert!(stdout.contains("Custom tight limits"), "{stdout}");

    let saved =
        sorometer_report::Report::from_json(&fs::read_to_string(&report_path).unwrap()).unwrap();
    assert_eq!(saved.limits.source, "Custom tight limits");
    assert_eq!(saved.limits.instructions, 100);

    fs::write(
        &generous,
        r#"
source = "Custom generous limits"
instructions = 400_000_000
mem_bytes = 41_943_040
disk_read_entries = 200
write_entries = 200
ledger_entries = 400
disk_read_bytes = 200_000
write_bytes = 132_096
contract_events_size_bytes = 16_384
"#,
    )
    .unwrap();

    let ok = bin()
        .args(["run", "-c"])
        .arg(&config)
        .args(["--limits"])
        .arg(&generous)
        .output()
        .unwrap();
    let ok_stdout = String::from_utf8_lossy(&ok.stdout);
    assert!(ok.status.success(), "{ok_stdout}");
    assert!(ok_stdout.contains("Custom generous limits"), "{ok_stdout}");

    let mainnet = bin()
        .args(["run", "-c"])
        .arg(&config)
        .args(["--limits", "mainnet"])
        .output()
        .unwrap();
    assert!(mainnet.status.success());

    let missing = bin()
        .args(["run", "-c"])
        .arg(&config)
        .args(["--limits", "does-not-exist.toml"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2));
}
