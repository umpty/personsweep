//! The command line: arguments in, output and exit code out.

mod help;
mod json;
mod output;
mod sarif;
mod scan;
mod text;

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};

use self::help::{HELP, KINDS_HELP, SCAN_HELP};
use self::output::Output;
use crate::fault;
use crate::kind::Kind;
use crate::shown::{masked, shown};

const FOUND: u8 = 1;
const WRONG_USAGE: u8 = 2;
const UNFINISHED: u8 = 3;

/// Finds personal data in logs, dumps, archives and repositories, always masked
#[derive(Debug, Parser)]
#[command(name = "personsweep", version, after_help = HELP)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Look for personal data in files, and in everything inside them
    #[command(after_help = SCAN_HELP)]
    Scan(Scan),
    /// List the kinds of personal data that are looked for
    #[command(after_help = KINDS_HELP)]
    Kinds,
    /// Print the completion script for a shell
    Completions { shell: clap_complete::Shell },
    /// Print the manual page of the program or of one command
    Man { command: Option<Page> },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Page {
    Scan,
    Kinds,
}

#[derive(Debug, Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is an option of the command line"
)]
struct Scan {
    /// Files and directories to read. - is the standard input
    #[arg(value_name = "PATH", required = true)]
    paths: Vec<PathBuf>,
    /// Look only for these kinds, with commas between them
    #[arg(long, value_name = "KIND", value_delimiter = ',', value_parser = kind)]
    kinds: Vec<Kind>,
    /// List what is only possibly personal data too, and count it for the exit code
    #[arg(long)]
    possible: bool,
    /// Leave out files and directories with this name or pattern. Can be given more than once
    #[arg(long, value_name = "PATTERN")]
    exclude: Vec<String>,
    /// Leave out the history of Git repositories
    #[arg(long)]
    no_history: bool,
    /// Read accepted findings from this file
    #[arg(long, value_name = "FILE")]
    accept: Option<PathBuf>,
    /// Print one JSON object for each finding
    #[arg(long)]
    json: bool,
    /// Print SARIF 2.1.0
    #[arg(long, conflicts_with = "json")]
    sarif: bool,
    /// Write the result to this file, which only you can read
    #[arg(long, short, value_name = "FILE")]
    output: Option<PathBuf>,
    /// How much one file may unpack to, such as 20G. By default 1100 times its size, and at least 256M
    #[arg(long, value_name = "SIZE", value_parser = size)]
    max_unpacked: Option<u64>,
    /// How many files are read at the same time
    #[arg(long, value_name = "NUMBER", value_parser = clap::value_parser!(u16).range(1..=256))]
    threads: Option<u16>,
    /// Name every file that was not read, however many there are
    #[arg(long, short, conflicts_with = "quiet")]
    verbose: bool,
    /// Leave out the summary. What was not read is still named
    #[arg(long, short)]
    quiet: bool,
}

/// Why the program stops.
#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("{0}")]
    Usage(String),
    #[error("cannot write the output: {0}")]
    Output(#[from] io::Error),
}

fn kind(id: &str) -> Result<Kind, String> {
    let found = Kind::ALL.iter().copied().find(|kind| kind.id() == id);
    found.ok_or_else(|| "personsweep kinds lists them".to_owned())
}

fn size(text: &str) -> Result<u64, String> {
    let wrong = || "it is a number with K, M, G or T behind it".to_owned();
    let (digits, shift) = match text.char_indices().next_back() {
        Some((at, 'K' | 'k')) => (&text[..at], 10),
        Some((at, 'M' | 'm')) => (&text[..at], 20),
        Some((at, 'G' | 'g')) => (&text[..at], 30),
        Some((at, 'T' | 't')) => (&text[..at], 40),
        _ => (text, 0),
    };
    let number: u64 = digits.parse().map_err(|_| wrong())?;
    number
        .checked_mul(1 << shift)
        .filter(|size| *size > 0)
        .ok_or_else(wrong)
}

/// Runs the program with the arguments of the process.
pub fn main() -> ExitCode {
    keep_content_out_of_panics();
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return explain(&error),
    };
    let result = match cli.command {
        Command::Scan(scan) => scan::run(&scan),
        Command::Kinds => print(kinds().as_bytes()),
        Command::Completions { shell } => print(&completions(shell)),
        Command::Man { command } => manual(command).and_then(|page| print(&page)),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        // Whoever reads has seen enough, and that is not a fault.
        Err(Failure::Output(error)) if error.kind() == io::ErrorKind::BrokenPipe => {
            ExitCode::from(UNFINISHED)
        }
        Err(failure) => {
            complain(&failure.to_string());
            ExitCode::from(match failure {
                Failure::Usage(_) => WRONG_USAGE,
                Failure::Output(_) => UNFINISHED,
            })
        }
    }
}

/// Writes a message to stderr. There is nowhere to report a failure to do so.
fn complain(message: &str) {
    let _ = writeln!(io::stderr(), "{}", complaint(message));
}

/// A message can quote an argument, a path or an error of the system.
fn complaint(message: &str) -> String {
    format!("personsweep: {}", shown(message.as_bytes()))
}

/// A message of a panic can quote the data that caused it, so only the place is
/// shown.
fn keep_content_out_of_panics() {
    std::panic::set_hook(Box::new(|panic| {
        if fault::is_guarded() {
            return;
        }
        let place = panic
            .location()
            .map_or_else(String::new, |place| format!(" at {place}"));
        complain(&format!("stopped by a fault in the program{place}"));
    }));
}

/// Prints help and version to stdout, and wrong usage to stderr with the usage
/// line, which the parser leaves out for some errors.
fn explain(error: &clap::Error) -> ExitCode {
    let message = error.to_string();
    if !error.use_stderr() {
        return match print(message.as_bytes()) {
            Ok(_) => ExitCode::SUCCESS,
            Err(_) => ExitCode::from(UNFINISHED),
        };
    }
    let mut stderr = io::stderr();
    // The parser quotes the argument that is wrong.
    let _ = stderr.write_all(&masked(message.as_bytes()));
    if !message.contains("Usage: ") {
        let _ = writeln!(stderr, "\n{}", usage());
    }
    ExitCode::from(WRONG_USAGE)
}

/// The usage line of the command that was given, or of the program.
fn usage() -> clap::builder::StyledStr {
    let mut program = Cli::command();
    program.build();
    let name = std::env::args_os().nth(1).unwrap_or_default();
    match program.find_subcommand_mut(name) {
        Some(command) => command.render_usage(),
        None => program.render_usage(),
    }
}

fn print(content: &[u8]) -> Result<u8, Failure> {
    let mut out = Output::stdout();
    out.write_all(content)?;
    out.finish()?;
    Ok(0)
}

fn kinds() -> String {
    let lines = Kind::ALL
        .iter()
        .map(|kind| format!("{:<10}{}\n", kind.id(), kind.title()));
    lines.collect()
}

fn completions(shell: clap_complete::Shell) -> Vec<u8> {
    let mut script = Vec::new();
    clap_complete::generate(shell, &mut Cli::command(), "personsweep", &mut script);
    script
}

fn manual(page: Option<Page>) -> Result<Vec<u8>, Failure> {
    let mut program = Cli::command().disable_help_subcommand(true);
    program.build();
    let name = page.map(|page| match page {
        Page::Scan => "scan",
        Page::Kinds => "kinds",
    });
    let command = match name.and_then(|name| program.find_subcommand(name)) {
        Some(command) => command.clone(),
        None => program,
    };
    let mut page = Vec::new();
    clap_mangen::Man::new(command).render(&mut page)?;
    Ok(page)
}

/// `1 file` or `3 files`.
fn count(number: u64, one: &str, many: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_shows_no_value() {
        assert_eq!(
            complaint("cannot write klant-999900055/\u{1b}[31m"),
            "personsweep: cannot write klant-*********/\\u{1b}[31m"
        );
    }

    const STARTED: &str = "PERSONSWEEP_TEST_PANICS";

    #[test]
    fn reads_sizes() {
        assert_eq!(size("12"), Ok(12));
        assert_eq!(size("20G"), Ok(20 << 30));
        assert_eq!(size("1k"), Ok(1024));
        for wrong in ["", "G", "-1", "0", "1.5G", "99999999999T", "1GB"] {
            assert!(size(wrong).is_err(), "{wrong}");
        }
    }

    /// Only for the process that the test below starts.
    #[test]
    fn panics_when_asked() {
        if let Some(content) = std::env::var_os(STARTED) {
            keep_content_out_of_panics();
            std::panic::panic_any(content.into_string().unwrap());
        }
    }

    #[test]
    fn a_panic_shows_nothing_of_a_file() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--nocapture", "cli::tests::panics_when_asked"])
            .env(STARTED, "bsn=999900055")
            .env("RUST_BACKTRACE", "full")
            .output()
            .unwrap();
        assert!(!output.status.success());
        let shown = [output.stdout, output.stderr].concat();
        let shown = String::from_utf8_lossy(&shown);
        assert!(
            shown.contains("stopped by a fault in the program at"),
            "{shown}"
        );
        assert!(!shown.contains("999900055"), "{shown}");
    }
}
