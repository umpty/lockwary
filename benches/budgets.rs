//! Measures the budgets of `docs/brief.md` and fails when one is exceeded.
//!
//! Uses two `package-lock.json` files of 20,000 packages in `target/budgets`,
//! the second one with one package in fifty updated.
#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

const BINARY: &str = env!("CARGO_BIN_EXE_lockwary");
const PACKAGES: usize = 20_000;
const STARTS: usize = 200;
const ROUNDS: usize = 5;
const MAX_START: Duration = Duration::from_millis(50);
const MAX_COMPARE: Duration = Duration::from_secs(2);
const MAX_RESIDENT_MIB: u64 = 300;

fn main() -> ExitCode {
    match measure() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) | Err(_) => ExitCode::FAILURE,
    }
}

/// Returns whether every budget is met.
fn measure() -> io::Result<bool> {
    let mut out = io::stdout().lock();
    let (old, new) = files();
    let (old, new) = (
        old.to_string_lossy().into_owned(),
        new.to_string_lossy().into_owned(),
    );
    let mut starts: Vec<Duration> = (0..STARTS).map(|_| time(&["--version"])).collect();
    starts.sort();
    let start = starts[STARTS * 99 / 100];
    writeln!(
        out,
        "start, 99th percentile: {start:?}, maximum: {:?}",
        starts[STARTS - 1]
    )?;

    let arguments = ["--old", old.as_str(), "--new", new.as_str()];
    let compare = (0..ROUNDS)
        .map(|_| time(&arguments))
        .min()
        .unwrap_or_default();
    writeln!(
        out,
        "two files of {PACKAGES} packages, best of {ROUNDS}: {compare:?}"
    )?;
    let resident = resident_mib(&arguments);
    writeln!(out, "resident memory of the same: {resident:?} MiB")?;

    let is_within = start < MAX_START
        && compare < MAX_COMPARE
        && resident.is_some_and(|mib| mib < MAX_RESIDENT_MIB);
    writeln!(
        out,
        "{}",
        if is_within {
            "within budget"
        } else {
            "OVER BUDGET"
        }
    )?;
    Ok(is_within)
}

fn time(arguments: &[&str]) -> Duration {
    let start = Instant::now();
    let status = Command::new(BINARY)
        .args(arguments)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("the program starts");
    assert!(status.code().is_some_and(|code| code <= 1), "{arguments:?}");
    start.elapsed()
}

/// Asks the `time` of the system, which reports bytes on macOS and KiB on Linux.
fn resident_mib(arguments: &[&str]) -> Option<u64> {
    let (option, label, unit) = if cfg!(target_os = "macos") {
        ("-l", "maximum resident set size", 1024 * 1024)
    } else {
        ("-v", "Maximum resident set size", 1024)
    };
    let output = Command::new("/usr/bin/time")
        .arg(option)
        .arg(BINARY)
        .args(arguments)
        .output()
        .ok()?;
    let report = String::from_utf8(output.stderr).ok()?;
    let line = report.lines().find(|line| line.contains(label))?;
    let number = line
        .split_whitespace()
        .find_map(|word| word.parse::<u64>().ok())?;
    Some(number / unit)
}

fn lock(shift: usize) -> String {
    let mut text = String::from(
        "{\n  \"name\": \"big\",\n  \"lockfileVersion\": 3,\n  \"packages\": {\n    \"\": {\"dependencies\": {\"p0\": \"^1\"}}",
    );
    for number in 0..PACKAGES {
        let version = if number % 50 == 0 { shift } else { 0 };
        _ = write!(
            text,
            ",\n    \"node_modules/p{number}\": {{\n      \"version\": \"1.0.{version}\",\n      \"resolved\": \"https://registry.npmjs.org/p{number}/-/p{number}-1.0.{version}.tgz\",\n      \"integrity\": \"sha512-{:A<86}==\",\n      \"dependencies\": {{\"p{}\": \"^1\"}}\n    }}",
            format!("{number}{version}"),
            (number + 1) % PACKAGES
        );
    }
    text.push_str("\n  }\n}\n");
    text
}

fn files() -> (PathBuf, PathBuf) {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/budgets");
    fs::create_dir_all(&directory).expect("the directory can be made");
    let old = directory.join("package-lock.json");
    let new = directory.join("newer").join("package-lock.json");
    fs::create_dir_all(new.parent().expect("a parent")).expect("the directory can be made");
    fs::write(&old, lock(0)).expect("the file can be made");
    fs::write(&new, lock(1)).expect("the file can be made");
    (old, new)
}
