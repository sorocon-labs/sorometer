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
