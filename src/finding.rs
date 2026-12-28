//! What was found in one file, and what was not looked at.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::sync::Arc;

use crate::detect::{Hit, Sink, Strength};
use crate::kind::{Kind, Kinds};
use crate::shown::shown;

/// Places that are counted apart. What is in others is counted as text.
const MOST_PLACES: usize = 100_000;
/// The numbers of the first lines that are kept for each finding.
pub(crate) const MOST_LINES: usize = 20;
/// A column is what its numbers are when at least this many different ones pass
/// the check.
const ENOUGH_DIFFERENT: usize = 10;
/// And when this share of all of them does, in percent.
const NEARLY_ALL: u64 = 95;
/// Different numbers that are remembered to tell a column.
const MOST_REMEMBERED: usize = 64;

/// Where in a file something is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Place {
    /// In the name of the file or directory.
    Name,
    /// In the text.
    Text,
    /// In a column of a table, or of a file with columns.
    Column {
        table: Option<Arc<str>>,
        /// Counted from one.
        number: u32,
        /// The name, where it is known and is not a value itself.
        name: Option<Arc<str>>,
    },
    /// In the message of a commit or a tag.
    Message,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Certainty {
    Sure,
    Possible,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Finding {
    pub place: Place,
    pub kind: Kind,
    pub certainty: Certainty,
    /// How many values there are.
    pub values: u64,
    /// In how many lines, or rows of a table.
    pub rows: u64,
    /// The first of those lines, counted from one.
    pub lines: Vec<u64>,
    /// Where the first value starts in its line, counted from one.
    pub character: u64,
    /// In how many versions of the file, in the history of a repository.
    pub versions: u64,
}

/// What one kind did in one place.
#[derive(Debug, Default)]
struct Count {
    sure: Lines,
    possible: Lines,
    tested: u64,
    passed: Lines,
    different: HashSet<u64>,
}

#[derive(Debug, Default)]
struct Lines {
    values: u64,
    rows: u64,
    first: Vec<u64>,
    character: u64,
    last: Option<u64>,
}

impl Lines {
    fn add(&mut self, position: Position) {
        if self.values == 0 {
            self.character = position.character;
        }
        self.values += 1;
        if self.last == Some(position.row) {
            return;
        }
        self.last = Some(position.row);
        self.rows += 1;
        if self.first.len() < MOST_LINES && self.first.last() != Some(&position.line) {
            self.first.push(position.line);
        }
    }

    fn merge(&mut self, other: Self) {
        if self.values == 0 {
            self.character = other.character;
        }
        self.values += other.values;
        self.rows += other.rows;
        self.first.extend(other.first);
        self.first.sort_unstable();
        self.first.dedup();
        self.first.truncate(MOST_LINES);
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Position {
    pub line: u64,
    /// The number of the row or line, to count each only once.
    pub row: u64,
    pub character: u64,
}

/// What was counted in one place, by the number of the kind.
type Counts = [Option<Box<Count>>; Kind::ALL.len()];

/// Remembers where the counts of a place are, so that they are not looked up for
/// every number.
pub(crate) type Slot = Cell<Option<usize>>;

/// Counts what is found in one file.
#[derive(Debug, Default)]
pub(crate) struct Tally {
    places: Vec<(Place, Counts)>,
    numbers: HashMap<Place, usize>,
    examples: u64,
    hasher: RandomState,
    /// Whether the file has text in it that is encoded and was not decoded.
    pub(crate) encoded: bool,
    /// Whether a mail has parts inside parts to a depth that is not read.
    pub(crate) deep: bool,
    /// Pictures, sound, films and fonts that were in base64 in the text.
    pub(crate) media: Vec<&'static str>,
}

impl Tally {
    /// A place to count in for the text that comes next.
    pub(crate) fn at<'tally>(
        &'tally mut self,
        place: &'tally Place,
        slot: &'tally Slot,
        position: Position,
    ) -> At<'tally> {
        At {
            tally: self,
            place,
            slot,
            position,
        }
    }

    /// Known examples, which are counted and not reported.
    pub(crate) fn examples(&self) -> u64 {
        self.examples
    }

    fn count(&mut self, place: &Place, slot: &Slot, kind: Kind) -> &mut Count {
        // A dump with more tables than any database has is made to fill the memory.
        let place = if self.places.len() < MOST_PLACES {
            place
        } else {
            &Place::Text
        };
        let number = slot.get().unwrap_or_else(|| {
            let next = self.places.len();
            let number = *self.numbers.entry(place.clone()).or_insert(next);
            if number == next {
                self.places.push((place.clone(), Counts::default()));
            }
            slot.set(Some(number));
            number
        });
        self.places[number].1[kind as usize].get_or_insert_default()
    }

    /// The findings, in the order of the file.
    pub(crate) fn findings(self) -> Vec<Finding> {
        let mut findings = Vec::new();
        for (place, counts) in self.places {
            let counts = Kind::ALL.iter().copied().zip(counts);
            let counts: Vec<(Kind, Box<Count>)> = counts
                .filter_map(|(kind, count)| Some((kind, count?)))
                .collect();
            let columns = counts.iter().filter(|(_, count)| count.is_a_column());
            let columns: Kinds = columns.map(|(kind, _)| *kind).collect();
            for (kind, mut count) in counts {
                if columns.has(kind) {
                    count.sure.merge(std::mem::take(&mut count.passed));
                    count.possible = Lines::default();
                } else if !columns.is_empty() && Kinds::NATIONAL.with(Kind::Card).has(kind) {
                    // The same numbers, which are known to be of another kind.
                    count.possible = Lines::default();
                }
                if matches!(place, Place::Column { .. }) && count.is_nearly_sure() {
                    count.sure.merge(std::mem::take(&mut count.possible));
                }
                for (certainty, lines) in [
                    (Certainty::Sure, count.sure),
                    (Certainty::Possible, count.possible),
                ] {
                    if lines.values > 0 {
                        findings.push(Finding {
                            place: place.clone(),
                            kind,
                            certainty,
                            values: lines.values,
                            rows: lines.rows,
                            lines: lines.first,
                            character: lines.character,
                            versions: 1,
                        });
                    }
                }
            }
        }
        findings.sort_by(|one, other| {
            let key = |finding: &Finding| {
                (
                    finding.certainty,
                    finding.lines.first().copied(),
                    finding.character,
                    finding.kind,
                )
            };
            one.place
                .cmp(&other.place)
                .then_with(|| key(one).cmp(&key(other)))
        });
        findings
    }
}

impl Count {
    /// Whether so many values of a column are sure by their form that the others of
    /// the same kind are too.
    fn is_nearly_sure(&self) -> bool {
        self.sure.values >= ENOUGH_DIFFERENT as u64 && self.sure.values >= self.possible.values
    }

    /// Whether nearly all numbers here pass a check that few others pass.
    fn is_a_column(&self) -> bool {
        self.different.len() >= ENOUGH_DIFFERENT
            && self.passed.values * 100 >= self.tested * NEARLY_ALL
    }
}

/// Counts at one place in the file.
pub(crate) struct At<'tally> {
    tally: &'tally mut Tally,
    place: &'tally Place,
    slot: &'tally Slot,
    position: Position,
}

impl At<'_> {
    fn position(&self, start: usize) -> Position {
        Position {
            character: self.position.character + start as u64 + 1,
            ..self.position
        }
    }
}

impl Sink for At<'_> {
    fn encoded(&mut self, media: Option<&'static str>) {
        match media {
            Some(what) => self.tally.media.push(what),
            None => self.tally.encoded = true,
        }
    }

    fn hit(&mut self, hit: Hit) {
        if hit.strength == Strength::Example {
            self.tally.examples += 1;
            return;
        }
        let position = self.position(hit.start);
        let count = self.tally.count(self.place, self.slot, hit.kind);
        match hit.strength {
            Strength::Sure => count.sure.add(position),
            _ => count.possible.add(position),
        }
    }

    fn counted(&mut self, tested: Kinds, passed: Kinds, number: &[u8], start: usize) {
        let hash = (!passed.is_empty()).then(|| self.tally.hasher.hash_one(number));
        for kind in tested.iter() {
            let position = self.position(start);
            let count = self.tally.count(self.place, self.slot, kind);
            count.tested += 1;
            if passed.has(kind) {
                count.passed.add(position);
                if count.different.len() < MOST_REMEMBERED {
                    count.different.extend(hash);
                }
            }
        }
    }
}

/// Why something was not read.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Reason {
    Failed(String),
    Encrypted,
    Damaged,
    Format(&'static str),
    Binary,
    TextEnds,
    /// Content in base64 or the like, which is not decoded.
    Encoded,
    /// Something in an archive that its list does not name.
    Unlisted,
    /// A link, or something else that says where the content is.
    Elsewhere(&'static str),
    TooDeep,
    TooLarge,
    TooMuch,
    /// So many objects of a repository are not there or cannot be understood.
    Missing(u64),
    /// This program failed on it.
    Fault,
}

impl Reason {
    /// The name in JSON.
    pub(crate) fn id(&self) -> &'static str {
        match self {
            Self::Failed(_) => "failed",
            Self::Encrypted => "encrypted",
            Self::Damaged => "damaged",
            Self::Format(_) => "format",
            Self::Binary => "binary",
            Self::TextEnds => "text_ends",
            Self::Encoded => "encoded",
            Self::Unlisted => "unlisted",
            Self::Elsewhere(_) => "elsewhere",
            Self::TooDeep => "too_deep",
            Self::TooLarge => "too_large",
            Self::TooMuch => "too_much",
            Self::Missing(_) => "missing",
            Self::Fault => "fault",
        }
    }
}

impl std::fmt::Display for Reason {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            // It can have the path in it.
            Self::Failed(error) => return formatter.write_str(&shown(error.as_bytes())),
            Self::Encrypted => "encrypted",
            Self::Damaged => "damaged, and read up to there",
            Self::Format(what) | Self::Elsewhere(what) => what,
            Self::Unlisted => {
                "has something between its files that its list does not name, and that was not read"
            }
            Self::Binary => "not text and not a known format. Only the loose text in it was read",
            Self::TextEnds => "has parts that are not text. Only the loose text in them was read",
            Self::Encoded => "has content in base64 or another encoding, which was not decoded",
            Self::TooDeep => "too many archives or parts inside each other",
            Self::TooLarge => "too large to hold in memory",
            Self::Fault => "not understood, because of a fault in personsweep. Please report it",
            Self::Missing(1) => "an object that is not there or is damaged",
            Self::Missing(_) => "objects that are not there or are damaged",
            Self::TooMuch => "unpacks to more than --max-unpacked allows. The rest was not read",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::{Context, scan};

    #[test]
    fn an_error_of_the_system_hides_values() {
        let shown =
            Reason::Failed("no such file: /backup/klant 999900055/x".to_owned()).to_string();
        assert_eq!(shown, "no such file: /backup/klant *********/x");
    }

    fn tally(lines: &[String]) -> Vec<Finding> {
        let (mut tally, slot) = (Tally::default(), Slot::default());
        for (row, line) in lines.iter().enumerate() {
            let position = Position {
                line: row as u64 + 1,
                row: row as u64,
                character: 0,
            };
            let mut at = tally.at(&Place::Text, &slot, position);
            scan(line.as_bytes(), Kinds::all(), Context::TEXT, &mut at);
        }
        tally.findings()
    }

    /// The numbers from here on that pass the check.
    fn numbers(from: u64, count: usize) -> Vec<String> {
        (from..)
            .map(|number| number.to_string())
            .filter(|number| crate::check::passes(Kind::NlBsn, number.as_bytes()))
            .take(count)
            .collect()
    }

    #[test]
    fn numbers_that_all_pass_are_sure_together() {
        let findings = tally(&numbers(999_900_000, 10));
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, Kind::NlBsn);
        assert_eq!(findings[0].certainty, Certainty::Sure);
        assert_eq!((findings[0].values, findings[0].rows), (10, 10));
    }

    #[test]
    fn a_few_that_pass_are_only_possible() {
        let findings = tally(&numbers(999_900_000, 9));
        assert!(
            findings
                .iter()
                .all(|finding| finding.certainty == Certainty::Possible)
        );
        let same = vec![numbers(999_900_000, 1)[0].clone(); 500];
        assert!(
            tally(&same)
                .iter()
                .all(|finding| finding.certainty == Certainty::Possible)
        );
    }

    #[test]
    fn numbers_that_count_up_are_not_a_column_of_them() {
        let lines: Vec<String> = (300_000_000..300_050_000_u32)
            .map(|number| number.to_string())
            .collect();
        assert!(
            tally(&lines)
                .iter()
                .all(|finding| finding.certainty == Certainty::Possible)
        );
    }

    #[test]
    fn keeps_the_first_lines_and_counts_the_others() {
        let numbers = numbers(999_900_000, 50);
        let lines: Vec<String> = numbers
            .iter()
            .map(|number| format!("bsn={number} bsn={number}"))
            .collect();
        let findings = tally(&lines);
        assert_eq!((findings[0].values, findings[0].rows), (100, 50));
        assert_eq!(findings[0].lines, (1..=20).collect::<Vec<u64>>());
        assert_eq!(findings[0].character, 5);
    }
}
