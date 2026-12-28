//! Measures the budgets of `docs/brief.md` and fails when one is exceeded.
#![forbid(unsafe_code)]

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

const BINARY: &str = env!("CARGO_BIN_EXE_personsweep");
const SIZE: u64 = 1_000_000_000;
const STARTS: usize = 200;
const ROUNDS: usize = 5;
const MAX_START: Duration = Duration::from_millis(50);
const MAX_SCAN: Duration = Duration::from_secs(15);
const MAX_RESIDENT_MIB: u64 = 100;

fn main() -> ExitCode {
    match measure() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) | Err(_) => ExitCode::FAILURE,
    }
}

/// Returns whether every budget is met.
fn measure() -> io::Result<bool> {
    let mut out = io::stdout().lock();
    let mut starts: Vec<Duration> = (0..STARTS).map(|_| time(&["--version"])).collect();
    starts.sort();
    let start = starts[STARTS * 99 / 100];
    writeln!(
        out,
        "start: median {:?}, 99th percentile {start:?}",
        starts[STARTS / 2]
    )?;
    let mut is_within = start < MAX_START;
    for (name, line) in [
        ("log", log as fn(u64) -> String),
        ("table", table),
        ("dump", dump),
    ] {
        let path = file(name, line)?;
        let path = path.display().to_string();
        let mut scans: Vec<Duration> = (0..ROUNDS)
            .map(|_| time(&["scan", "--quiet", &path]))
            .collect();
        scans.sort();
        let resident = resident_mib(&path);
        writeln!(
            out,
            "{name} of 1 GB: median {:?}, {:?} to {:?}, {resident:?} MiB of memory",
            scans[ROUNDS / 2],
            scans[0],
            scans[ROUNDS - 1]
        )?;
        is_within &=
            scans[ROUNDS / 2] < MAX_SCAN && resident.is_some_and(|mib| mib < MAX_RESIDENT_MIB);
        fs::remove_file(path)?;
    }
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
    let mut command = Command::new(BINARY);
    command
        .args(arguments)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.status().expect("the program starts");
    start.elapsed()
}

fn resident_mib(path: &str) -> Option<u64> {
    let (option, unit) = if cfg!(target_os = "macos") {
        ("-l", 1 << 20)
    } else {
        ("-v", 1 << 10)
    };
    let mut command = Command::new("/usr/bin/time");
    command
        .args([option, BINARY, "scan", "--quiet", path])
        .stdout(Stdio::null());
    let text = String::from_utf8_lossy(&command.output().ok()?.stderr).into_owned();
    let line = text
        .lines()
        .find(|line| line.to_lowercase().contains("maximum resident set size"))?;
    let number: u64 = line
        .split(|byte: char| !byte.is_ascii_digit())
        .find(|part| !part.is_empty())?
        .parse()
        .ok()?;
    Some(number / unit)
}

/// One line in a thousand has a value.
fn log(number: u64) -> String {
    let time = format!(
        "2026-05-01T10:{:02}:{:02}.{:03}Z",
        number / 60 % 60,
        number % 60,
        number % 1000
    );
    match number % 1000 {
        7 => format!(
            "{time} INFO login user=ada{number}@made-up-mail.eu from 10.0.3.{}\n",
            number % 256
        ),
        _ => format!(
            "{time} INFO [worker-{}] GET /api/v1/orders/{} 200 {} ms id={:016x} agent=\"curl/8.9.1\"\n",
            number % 16,
            300_000_000 + number,
            number % 977,
            number.wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ),
    }
}

fn table(number: u64) -> String {
    if number == 0 {
        return "id,created,name,number,total,note\n".to_owned();
    }
    format!(
        "{number},2026-05-01 10:{:02}:00,\"Zork Quibble\",{},{}.50,\"some words, and more\"\n",
        number % 60,
        300_000_000 + number,
        number % 977
    )
}

fn dump(number: u64) -> String {
    let row = format!(
        "({number},'2026-05-01 10:{:02}:00','Zork Quibble',{},{}.50,'some words, and\\nmore')",
        number % 60,
        300_000_000 + number,
        number % 977
    );
    match number % 5000 {
        0 => format!("INSERT INTO `orders` VALUES {row},"),
        4999 => format!("{row};\n"),
        _ => format!("{row},"),
    }
}

fn file(name: &str, line: fn(u64) -> String) -> io::Result<PathBuf> {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let mut file = BufWriter::new(File::create(&path)?);
    let (mut written, mut number) = (0, 0);
    while written < SIZE {
        let line = line(number);
        file.write_all(line.as_bytes())?;
        written += line.len() as u64;
        number += 1;
    }
    file.flush()?;
    Ok(path)
}
