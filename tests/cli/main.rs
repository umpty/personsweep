//! Runs the program as a user does.

mod account;
mod archives;
mod history;
mod hostile;
mod leaks;
mod mail;
mod names;
mod notations;
mod result;
mod tables;
mod texts;
mod third;
mod usage;

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::Value;
use tempfile::TempDir;

/// Three rows with made up values, of a range that is not given out.
const TABLE: &str = "id,bsn,email\n1,999900055,ada.kestrel@made-up-mail.eu\n2,999900018,zork.quibble@made-up-mail.eu\n";
/// Parts of those values that no output may have.
const MARKS: [&str; 6] = ["99990", "900055", "900018", "kestrel", "quibble", "made-up"];

struct Run {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Run {
    fn lines(&self) -> Vec<Value> {
        let line = |line| serde_json::from_str(line).expect("every line is an object");
        self.out.lines().map(line).collect()
    }

    /// The objects of one type.
    fn of(&self, kind: &str) -> Vec<Value> {
        self.lines()
            .into_iter()
            .filter(|line| line["type"] == kind)
            .collect()
    }

    /// Fails when a part of a value is shown.
    fn shows_nothing(&self) -> &Self {
        for mark in MARKS {
            assert!(
                !self.out.contains(mark) && !self.err.contains(mark),
                "{mark}\n{}{}",
                self.out,
                self.err
            );
        }
        self
    }
}

struct Place {
    directory: TempDir,
}

impl Place {
    fn new() -> Self {
        Self {
            directory: TempDir::with_prefix("personsweep-test-").expect("a temporary directory"),
        }
    }

    fn with(files: &[(&str, &str)]) -> Self {
        let place = Self::new();
        for (name, content) in files {
            place.write(name, content);
        }
        place
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    fn write(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(name);
        fs::create_dir_all(path.parent().expect("a directory")).expect("the directory is made");
        fs::write(&path, content).expect("the file is written");
        path
    }

    /// The names of all files, to see what was left behind.
    fn names(&self) -> Vec<String> {
        let mut names = Vec::new();
        let mut waiting = vec![self.directory.path().to_owned()];
        while let Some(directory) = waiting.pop() {
            for entry in fs::read_dir(directory)
                .expect("the directory is read")
                .flatten()
            {
                let path = entry.path();
                if path.is_dir() {
                    waiting.push(path);
                } else {
                    let name = path
                        .strip_prefix(self.directory.path())
                        .expect("it is inside");
                    names.push(name.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        names.sort();
        names
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_personsweep"));
        command
            .args(arguments)
            .current_dir(self.directory.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn run(&self, arguments: &[&str]) -> Run {
        self.run_with_input(arguments, b"")
    }

    fn run_with_input(&self, arguments: &[&str], input: &[u8]) -> Run {
        let mut child = self.command(arguments).spawn().expect("the program starts");
        let mut stdin = child.stdin.take().expect("stdin is a pipe");
        let input = input.to_vec();
        let writer = std::thread::spawn(move || stdin.write_all(&input));
        let output = child.wait_with_output().expect("the program ends");
        // A program that stops at wrong usage does not read its input.
        _ = writer.join();
        Run {
            code: output.status.code(),
            out: String::from_utf8(output.stdout).expect("the output is UTF-8"),
            err: String::from_utf8(output.stderr).expect("the messages are UTF-8"),
        }
    }
}

/// `path place kind values` of each finding.
fn found(run: &Run) -> Vec<String> {
    run.of("finding")
        .iter()
        .map(|line| {
            let text = |key: &str| line[key].as_str().unwrap_or_default().replace('\\', "/");
            format!(
                "{} | {} | {} {}",
                text("path"),
                text("place"),
                text("kind"),
                line["values"]
            )
        })
        .collect()
}
