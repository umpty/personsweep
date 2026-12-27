//! Reads text: lines, the statements of a dump and files with columns.

mod columns;
mod encoding;
mod sql;

use std::io::{self, Read};
use std::sync::Arc;

use self::columns::Layout;
pub(crate) use self::encoding::{Encoding, Utf8};
use self::sql::Dump;
use crate::detect::{self, Context};
use crate::finding::{Place, Position, Slot, Tally};
use crate::kind::Kinds;
use crate::label::{self, Label};
use crate::window::Window;

/// How much of the start tells whether a file has columns.
const SAMPLE: usize = 64 << 10;

/// What reads the text of one file and counts what is in it.
pub(crate) struct Reader<'tally, R> {
    window: Window<R>,
    kinds: Kinds,
    names_authors: bool,
    tally: &'tally mut Tally,
    /// The line that comes next, counted from one.
    line: u64,
    /// Characters of that line that were read before, of a long one.
    character: u64,
    row: u64,
    /// Bytes that no text has.
    strange: u64,
}

/// Whether all of the file was text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Text,
    /// A part of it was something else.
    Mixed,
}

impl<'tally, R: Read> Reader<'tally, R> {
    pub(crate) fn new(
        window: Window<R>,
        kinds: Kinds,
        names_authors: bool,
        tally: &'tally mut Tally,
    ) -> Self {
        Self {
            window,
            kinds,
            names_authors,
            tally,
            line: 1,
            character: 0,
            row: 0,
            strange: 0,
        }
    }

    /// Reads everything. What was counted before an error stays counted.
    pub(crate) fn read(mut self) -> io::Result<Outcome> {
        if self.window.peek(3)? == b"\xef\xbb\xbf" {
            self.window.skip(3);
        }
        let layout = Layout::of(self.window.peek(SAMPLE)?);
        let mut dump = Dump::default();
        let slot = Slot::default();
        if let Some(layout) = layout {
            self.columns(&layout)?;
        }
        while let Some(mut piece) = self.window.piece()? {
            let start = statement_start(self.window.text(&piece));
            if self.character == 0 && !start.is_empty() {
                if self.statement(&start, &mut dump)? {
                    continue;
                }
                // Reading ahead can move what is in memory.
                match self.window.piece()? {
                    Some(same) => piece = same,
                    None => break,
                }
            }
            let text = self.window.text(&piece);
            self.strange += strange(text);
            let position = Position {
                line: self.line,
                row: self.row,
                character: self.character,
            };
            let context = Context {
                names_authors: self.names_authors,
                ..Context::TEXT
            };
            detect::scan(
                text,
                self.kinds,
                context,
                &mut self.tally.at(&Place::Text, &slot, position),
            );
            dump.notice(text);
            if piece.is_last {
                self.line += 1;
                self.row += 1;
                self.character = 0;
            } else {
                self.character += text.len() as u64;
            }
            self.window.finish(&piece);
        }
        let is_mixed = self.strange > 64 && self.strange * 200 > self.window.passed();
        Ok(if is_mixed {
            Outcome::Mixed
        } else {
            Outcome::Text
        })
    }

    /// Looks at one value of a table.
    fn cell(&mut self, column: &Column, value: &[u8]) {
        if value.len() < 7
            || !value
                .iter()
                .any(|byte| byte.is_ascii_digit() || *byte == b'@')
        {
            return;
        }
        let context = Context {
            label: column.label,
            is_cell: true,
            ..Context::TEXT
        };
        let position = Position {
            line: self.line,
            row: self.row,
            character: 0,
        };
        detect::scan(
            value,
            self.kinds,
            context,
            &mut self.tally.at(&column.place, &column.slot, position),
        );
    }
}

/// A column and what its name says.
struct Column {
    place: Place,
    slot: Slot,
    label: Label,
}

impl Column {
    fn new(table: Option<&Arc<str>>, name: Option<&str>, number: usize) -> Self {
        Self {
            slot: Slot::default(),
            label: name.map_or(Label::None, |name| label::of_name(name.as_bytes())),
            place: Place::Column {
                table: table.cloned(),
                name: name.map(Arc::from),
                number: u32::try_from(number + 1).unwrap_or(u32::MAX),
            },
        }
    }
}

/// The first bytes of a line that can be a statement, in capitals.
fn statement_start(text: &[u8]) -> Vec<u8> {
    let start = text
        .iter()
        .take(64)
        .position(|byte| !byte.is_ascii_whitespace());
    match start.map(|start| &text[start..]) {
        Some(line) if matches!(line[0], b'I' | b'i' | b'R' | b'r' | b'C' | b'c') => {
            line[..line.len().min(16)].to_ascii_uppercase()
        }
        _ => Vec::new(),
    }
}

/// How many bytes there are that text does not have.
fn strange(text: &[u8]) -> u64 {
    // In groups that a processor adds up at once.
    let one = |byte: u8| {
        u8::from(byte.wrapping_sub(1) < 31 && !matches!(byte, 9..=13 | 27) || byte == 127)
    };
    let few = |group: &[u8]| u64::from(group.iter().fold(0, |sum: u8, byte| sum + one(*byte)));
    text.chunks(128).map(few).sum()
}

#[cfg(test)]
mod tests;
