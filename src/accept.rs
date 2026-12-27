//! Findings that somebody has looked at and accepts, from a file.

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use globset::{GlobBuilder, GlobMatcher};
use serde::Deserialize;

use crate::finding::Finding;
use crate::kind::Kind;
use crate::open::Name;

const LARGEST: u64 = 16 << 20;

#[derive(Debug, thiserror::Error)]
pub(crate) enum Wrong {
    #[error("cannot read the file with accepted findings: {0}")]
    Unreadable(std::io::Error),
    #[error("the file with accepted findings is larger than 16 MiB")]
    TooLarge,
    /// The parser quotes what is wrong, which can hold anything, so only the line
    /// is told.
    #[error("line {0} of the file with accepted findings is not understood")]
    Syntax(usize),
    #[error("accepted finding {0}: {1}")]
    Entry(usize, String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    accept: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    path: String,
    kind: String,
    reason: String,
    place: Option<String>,
    at_most: Option<u64>,
    until: Option<toml::value::Datetime>,
}

struct Rule {
    path: GlobMatcher,
    anywhere: GlobMatcher,
    kind: Kind,
    place: Option<String>,
    at_most: u64,
    is_over: bool,
    was_used: bool,
}

/// The accepted findings.
#[derive(Default)]
pub(crate) struct Accepted {
    rules: Vec<Rule>,
}

impl Accepted {
    pub(crate) fn read(path: &Path) -> Result<Self, Wrong> {
        let size = fs::metadata(path).map_err(Wrong::Unreadable)?.len();
        if size > LARGEST {
            return Err(Wrong::TooLarge);
        }
        Self::parse(
            &fs::read_to_string(path).map_err(Wrong::Unreadable)?,
            today(),
        )
    }

    fn parse(text: &str, today: (u16, u8, u8)) -> Result<Self, Wrong> {
        let file: File = toml::from_str(text).map_err(|error| {
            let start = error.span().map_or(0, |span| span.start).min(text.len());
            let line = memchr::memchr_iter(b'\n', &text.as_bytes()[..start]).count() + 1;
            Wrong::Syntax(line)
        })?;
        let rules = file
            .accept
            .into_iter()
            .enumerate()
            .map(|(at, entry)| rule(entry, today).map_err(|what| Wrong::Entry(at + 1, what)))
            .collect::<Result<_, _>>()?;
        Ok(Self { rules })
    }

    /// Whether this finding is accepted.
    pub(crate) fn accepts(&mut self, name: &Name, finding: &Finding) -> bool {
        if self.rules.is_empty() {
            return false;
        }
        let path = String::from_utf8_lossy(&name.raw()).replace('\\', "/");
        let place = finding.place.shown();
        let mut accepted = false;
        for rule in &mut self.rules {
            let fits = rule.kind == finding.kind
                && rule
                    .place
                    .as_ref()
                    .is_none_or(|expected| *expected == place)
                && (rule.path.is_match(&path) || rule.anywhere.is_match(&path));
            if fits {
                rule.was_used = true;
                accepted |= !rule.is_over && finding.values <= rule.at_most;
            }
        }
        accepted
    }

    /// The numbers of the entries that fit nothing, and of those whose date has
    /// passed.
    pub(crate) fn stale(&self) -> (Vec<usize>, Vec<usize>) {
        let numbers = |is: fn(&Rule) -> bool| {
            let rules = self.rules.iter().enumerate();
            rules
                .filter(|(_, rule)| is(rule))
                .map(|(at, _)| at + 1)
                .collect()
        };
        (
            numbers(|rule| !rule.was_used),
            numbers(|rule| rule.is_over && rule.was_used),
        )
    }
}

fn rule(entry: Entry, today: (u16, u8, u8)) -> Result<Rule, String> {
    let kind = Kind::ALL
        .iter()
        .copied()
        .find(|kind| kind.id() == entry.kind)
        .ok_or_else(|| "kind is not one of those in personsweep kinds".to_owned())?;
    if entry.reason.trim().is_empty() {
        return Err("reason is empty".to_owned());
    }
    let glob = |pattern: &str| {
        let glob = GlobBuilder::new(pattern).literal_separator(true).build();
        glob.map(|glob| glob.compile_matcher())
            .map_err(|_| "path is not a pattern".to_owned())
    };
    let is_over = match entry.until {
        None => false,
        Some(until) => {
            let date = until.date.ok_or_else(|| "until is not a date".to_owned())?;
            (date.year, date.month, date.day) < today
        }
    };
    Ok(Rule {
        path: glob(&entry.path)?,
        anywhere: glob(&format!("**/{}", entry.path))?,
        kind,
        place: entry.place,
        at_most: entry.at_most.unwrap_or(u64::MAX),
        is_over,
        was_used: false,
    })
}

/// The date of today in UTC.
fn today() -> (u16, u8, u8) {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    date(seconds / 86_400)
}

/// The date that is so many days after the first of January 1970.
fn date(days: u64) -> (u16, u8, u8) {
    let is_leap = |year: u64| {
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
    };
    let (mut rest, mut year) = (days, 1970);
    while rest >= 365 + u64::from(is_leap(year)) {
        rest -= 365 + u64::from(is_leap(year));
        year += 1;
    }
    let february = 28 + u64::from(is_leap(year));
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if rest < length {
            break;
        }
        rest -= length;
        month += 1;
    }
    let number = |value: u64| u8::try_from(value).unwrap_or(u8::MAX);
    (
        u16::try_from(year).unwrap_or(u16::MAX),
        number(month),
        number(rest + 1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::finding::{Certainty, Place};

    const TODAY: (u16, u8, u8) = (2026, 5, 10);

    fn finding(values: u64) -> Finding {
        Finding {
            place: Place::Text,
            kind: Kind::Iban,
            certainty: Certainty::Sure,
            values,
            rows: values,
            lines: vec![1],
            character: 1,
            versions: 1,
        }
    }

    fn accepts(entry: &str, path: &str, values: u64) -> bool {
        let text = format!("[[accept]]\nkind = \"iban\"\nreason = \"invented\"\n{entry}");
        let mut accepted = Accepted::parse(&text, TODAY).unwrap();
        accepted.accepts(&Name::new(Path::new(path)), &finding(values))
    }

    #[test]
    fn accepts_only_what_it_says() {
        assert!(accepts("path = \"tests/*.csv\"", "tests/a.csv", 5));
        assert!(accepts("path = \"tests/*.csv\"", "/home/x/tests/a.csv", 5));
        assert!(!accepts("path = \"tests/*.csv\"", "tests/deep/a.csv", 5));
        assert!(accepts("path = \"tests/**\"", "tests/deep/a.csv", 5));
        assert!(!accepts("path = \"*\"\nat_most = 4", "a", 5));
        assert!(accepts("path = \"*\"\nplace = \"text\"", "a", 5));
        assert!(!accepts("path = \"*\"\nplace = \"column 3\"", "a", 5));
    }

    #[test]
    fn a_date_ends_it() {
        assert!(accepts("path = \"*\"\nuntil = 2026-05-10", "a", 1));
        assert!(!accepts("path = \"*\"\nuntil = 2026-05-09", "a", 1));
    }

    #[test]
    fn says_what_is_wrong_without_quoting_it() {
        for (text, expected) in [
            ("[[accept]]\npath = 999900055", "line 2"),
            (
                "[[accept]]\npath = \"a\"\nkind = \"bsn\"\nreason = \"x\"",
                "accepted finding 1: kind",
            ),
            (
                "[[accept]]\npath = \"a\"\nkind = \"iban\"\nreason = \" \"",
                "reason is empty",
            ),
            (
                "[[accept]]\npath = \"a\"\nkind = \"iban\"\nreason = \"x\"\nuntil = 10:00:00",
                "until is not a date",
            ),
            (
                "[[accept]]\npath = \"[\"\nkind = \"iban\"\nreason = \"x\"",
                "path is not a pattern",
            ),
            ("accept = ", "line 1"),
        ] {
            let error = Accepted::parse(text, TODAY).err().unwrap().to_string();
            assert!(
                error.contains(expected) && !error.contains("999900055"),
                "{error}"
            );
        }
    }

    #[test]
    fn names_the_entries_that_do_nothing() {
        let text = "[[accept]]\npath = \"b\"\nkind = \"iban\"\nreason = \"x\"\n\
[[accept]]\npath = \"a\"\nkind = \"iban\"\nreason = \"x\"\nuntil = 2020-01-01\n";
        let mut accepted = Accepted::parse(text, TODAY).unwrap();
        assert!(!accepted.accepts(&Name::new(Path::new("a")), &finding(1)));
        assert_eq!(accepted.stale(), (vec![1], vec![2]));
    }

    #[test]
    fn counts_the_days() {
        assert_eq!(date(0), (1970, 1, 1));
        assert_eq!(date(11_016), (2000, 2, 29));
        assert_eq!(date(20_583), (2026, 5, 10));
        assert_eq!(date(20_818), (2026, 12, 31));
    }
}
