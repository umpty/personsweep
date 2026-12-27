//! The result for people.

use std::io::{self, Write};

use super::count;
use super::output::Output;
use super::scan::{Format, Judged, Total, size};
use crate::finding::{Certainty, Finding, Place, Reason};
use crate::open::Name;

pub(super) struct Text {
    out: Output,
    quiet: bool,
    lists_possible: bool,
    /// The file that the last findings were in, for those in its history.
    last: Option<String>,
}

impl Text {
    pub(super) fn new(out: Output, quiet: bool, lists_possible: bool) -> Self {
        Self {
            out,
            quiet,
            lists_possible,
            last: None,
        }
    }
}

/// Where it is, with the lines.
fn place(finding: &Finding) -> String {
    let others = finding.rows - 1;
    match finding.place {
        Place::Text | Place::Message => {
            let line = finding.lines.first().copied().unwrap_or(1);
            let more = if others > 0 {
                format!(" and {}", count(others, "other line", "other lines"))
            } else {
                String::new()
            };
            let message = if finding.place == Place::Message {
                "message, "
            } else {
                ""
            };
            format!("{message}line {line}:{}{more}", finding.character)
        }
        _ => finding.place.shown(),
    }
}

fn amount(finding: &Finding) -> String {
    let amount = amount_in_one(finding);
    match finding.versions {
        1 => amount,
        versions if amount.is_empty() => format!("in {versions} versions"),
        versions => format!("{amount}, in {versions} versions"),
    }
}

fn amount_in_one(finding: &Finding) -> String {
    let is_table = matches!(finding.place, Place::Column { .. });
    match (is_table, finding.rows == finding.values) {
        (true, true) => count(finding.rows, "row", "rows"),
        (true, false) => format!(
            "{} in {}",
            finding.values,
            count(finding.rows, "row", "rows")
        ),
        (false, true) => String::new(),
        (false, false) => format!("{} times", finding.values),
    }
}

fn title(judged: &Judged) -> String {
    let kind = judged.finding.kind;
    let is_one = judged.finding.values == 1;
    let title = if is_one { kind.title() } else { kind.titles() };
    match (judged.finding.certainty, judged.is_accepted) {
        (Certainty::Sure, false) => title.to_owned(),
        (Certainty::Sure, true) => format!("{title} (accepted)"),
        (Certainty::Possible, false) => format!("possibly {title}"),
        (Certainty::Possible, true) => format!("possibly {title} (accepted)"),
    }
}

impl Format for Text {
    fn findings(&mut self, name: &Name, findings: &[Judged]) -> io::Result<()> {
        let mut heading = name.shown();
        if let Some(commit) = &name.commit {
            let from = if commit.is_known {
                "first in commit"
            } else {
                "in no commit any more, object"
            };
            heading = format!(
                "{heading}  ({from} {})",
                &commit.id[..commit.id.len().min(12)]
            );
        }
        writeln!(self.out, "{heading}")?;
        self.last = Some(heading);
        let rows: Vec<[String; 3]> = findings
            .iter()
            .map(|judged| {
                [
                    place(&judged.finding),
                    title(judged),
                    amount(&judged.finding),
                ]
            })
            .collect();
        let width = |at: usize| {
            rows.iter()
                .map(|row| row[at].chars().count())
                .max()
                .unwrap_or(0)
        };
        let (first, second) = (width(0), width(1));
        for [place, title, amount] in &rows {
            let line = format!("  {place:<first$}  {title:<second$}  {amount}");
            writeln!(self.out, "{}", line.trim_end())?;
        }
        Ok(())
    }

    fn unread(&mut self, _: &Name, _: &Reason) -> io::Result<()> {
        Ok(())
    }

    fn end(mut self: Box<Self>, total: &Total) -> io::Result<()> {
        if !self.quiet {
            if self.last.is_some() {
                writeln!(self.out)?;
            }
            let found = match (total.sure, total.not_read) {
                (0, 0) => "No personal data found".to_owned(),
                (0, _) => "No personal data found in what was read".to_owned(),
                (values, _) => format!(
                    "Personal data: {} in {}",
                    count(values, "value", "values"),
                    count(total.files_with, "file", "files")
                ),
            };
            writeln!(
                self.out,
                "{found}. Read {}, {}",
                count(total.files, "file", "files"),
                size(total.bytes)
            )?;
            for line in self.notes(total) {
                writeln!(self.out, "{line}")?;
            }
        }
        self.out.finish()
    }
}

impl Text {
    /// What was found and is not listed, and what was not looked at.
    fn notes(&self, total: &Total) -> Vec<String> {
        let mut notes = Vec::new();
        if total.possible > 0 && !self.lists_possible {
            notes.push(format!(
                "Possible: {}. --possible lists them",
                count(total.possible, "other value", "other values")
            ));
        }
        if total.accepted > 0 {
            notes.push(format!(
                "Accepted: {}",
                count(total.accepted, "value", "values")
            ));
        }
        if total.examples > 0 {
            notes.push(format!(
                "Not counted: {}",
                count(total.examples, "known example", "known examples")
            ));
        }
        let mut left: Vec<String> = total
            .media
            .iter()
            .map(|(what, number)| kinds_of(*number, what))
            .collect();
        let passed = total.passed;
        for (number, one, many) in [
            (
                passed.links,
                "link to somewhere else",
                "links to somewhere else",
            ),
            (
                passed.devices,
                "device, pipe or socket",
                "devices, pipes and sockets",
            ),
            (
                passed.kernel,
                "directory of the kernel",
                "directories of the kernel",
            ),
        ] {
            if number > 0 {
                left.push(count(number, one, many));
            }
        }
        if !left.is_empty() {
            notes.push(format!("Not looked in: {}", left.join(", ")));
        }
        if passed.histories > 0 {
            notes.push(format!(
                "Left out by --no-history: {}",
                count(passed.histories, "history", "histories")
            ));
        }
        if total.shallow > 0 {
            let many = "repositories have only the last part of their history";
            notes.push(count(
                total.shallow,
                "repository has only the last part of its history",
                many,
            ));
        }
        if passed.excluded > 0 {
            notes.push(format!(
                "Left out by --exclude: {}",
                count(passed.excluded, "name", "names")
            ));
        }
        notes
    }
}

fn kinds_of(number: u64, what: &str) -> String {
    if what == "sound" {
        return count(number, "sound file", "sound files");
    }
    count(number, what, &format!("{what}s"))
}
