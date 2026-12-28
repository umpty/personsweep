//! Reads text: lines, the statements of a dump, files with columns and documents.

mod characters;
mod columns;
mod mail;
mod markup;
mod sql;
mod table;

use std::io::{self, Read};
use std::sync::Arc;

use self::characters::Characters;
pub(crate) use self::characters::is_text;
use self::columns::Layout;
pub(crate) use self::mail::media as media_of;
use self::mail::{Effect, Mime};
pub(crate) use self::markup::{Document, Scope, Strings, is_workbook, read_document, read_sheet};
use self::sql::Dump;
use self::table::exact_label;
use crate::detect::{self, Context};
use crate::finding::{Place, Position, Slot, Tally};
use crate::kind::Kinds;
use crate::label::{self, Label};
use crate::window::{LONGEST_LINE, Window};

/// How much of the start tells whether a file has columns.
const SAMPLE: usize = 64 << 10;

/// What reads the text of one file and counts what is in it.
pub(crate) struct Reader<'tally, R> {
    window: Window<Characters<R>>,
    kinds: Kinds,
    context: Context,
    tally: &'tally mut Tally,
    /// The line that comes next, counted from one.
    line: u64,
    /// Characters of that line that were read before, of a long one.
    character: u64,
    row: u64,
    /// Bytes in values that are something else than text.
    foreign: u64,
    /// The last line, when it is short enough to be a label.
    above: Vec<u8>,
    mime: Mime,
    /// What stands before the line that goes on, and where it started.
    held: Vec<u8>,
    held_at: Option<Position>,
    held_differs: bool,
}

impl<'tally, R: Read> Reader<'tally, R> {
    /// Up to `known` the file has numbers that belong to its format.
    pub(crate) fn new(
        inner: R,
        known: u64,
        kinds: Kinds,
        context: Context,
        tally: &'tally mut Tally,
    ) -> Self {
        Self {
            window: Window::new(Characters::new(inner, known)),
            kinds,
            context,
            tally,
            line: 1,
            character: 0,
            row: 0,
            foreign: 0,
            above: Vec::new(),
            mime: Mime::new(),
            held: Vec::new(),
            held_at: None,
            held_differs: false,
        }
    }

    /// Reads everything, and returns how many bytes were in parts that are not
    /// text. What was counted before an error stays counted.
    pub(crate) fn read(mut self) -> io::Result<u64> {
        if self.window.peek(3)? == b"\xef\xbb\xbf" {
            self.window.skip(3);
        }
        let sample = self.window.peek(SAMPLE)?;
        let layout = if sql::has_statements(sample) || mail::has_headers(sample) {
            None
        } else {
            Layout::of(sample)
        };
        if let Some(layout) = layout {
            self.columns(&layout)?;
        }
        self.lines()?;
        Ok(self.window.into_inner().finish()? + self.foreign)
    }

    fn lines(&mut self) -> io::Result<()> {
        let mut dump = Dump::default();
        let slot = Slot::default();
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
            let position = Position {
                line: self.line,
                row: self.row,
                character: self.character,
            };
            if self.character == 0 && piece.is_last {
                match self.mime.line(text) {
                    Effect::Nothing => {}
                    Effect::Encoded => self.tally.encoded = true,
                    Effect::Media(what) => self.tally.media.push(what),
                    Effect::Deep => self.tally.deep = true,
                }
                if self.mime.is_ldif_value(text) {
                    self.tally.encoded = true;
                }
            }
            let context = below(&mut self.above, self.context, text);
            detect::scan(
                text,
                self.kinds,
                context,
                &mut self.tally.at(&Place::Text, &slot, position),
            );
            // What is quoted-printable is read once more as it reads, and joined where
            // a line goes on. The line as it stands was read above.
            let quoted = (piece.is_last && self.mime.in_quoted())
                .then(|| (mail::quoted(text), text.to_vec()));
            let starts_table = [&b"CREATE TABLE"[..], b"CREATE UNLOGGED", b"CREATE TEMP"];
            let starts_table = starts_table.iter().any(|words| start.starts_with(words));
            dump.notice(text, starts_table && self.character == 0, piece.is_last);
            if piece.is_last {
                self.line += 1;
                self.row += 1;
                self.character = 0;
            } else {
                self.character += text.len() as u64;
            }
            self.window.finish(&piece);
            if let Some(((decoded, goes_on), original)) = quoted {
                if self.held.is_empty() {
                    self.held_at = Some(position);
                }
                self.held_differs |= goes_on
                    || !self.held.is_empty()
                    || decoded != original.strip_suffix(b"\r").unwrap_or(&original);
                self.held.extend(decoded);
                if !goes_on || self.held.len() > LONGEST_LINE {
                    self.read_held(&slot);
                }
            } else if !self.held.is_empty() {
                self.read_held(&slot);
            }
        }
        self.read_held(&slot);
        match self.mime.finish() {
            Effect::Nothing | Effect::Deep => {}
            Effect::Encoded => self.tally.encoded = true,
            Effect::Media(what) => self.tally.media.push(what),
        }
        Ok(())
    }

    /// Reads the joined lines of a part that is quoted-printable.
    fn read_held(&mut self, slot: &Slot) {
        let held = std::mem::take(&mut self.held);
        let differs = std::mem::take(&mut self.held_differs);
        if let (true, Some(position)) = (differs, self.held_at.take()) {
            detect::scan(
                &held,
                self.kinds,
                self.context,
                &mut self.tally.at(&Place::Text, slot, position),
            );
        }
        self.held_at = None;
    }

    /// Looks at one line that does not come from the file as it is.
    fn line(&mut self, slot: &Slot, text: &[u8]) {
        let position = Position {
            line: self.line,
            row: self.row,
            character: 0,
        };
        let context = below(&mut self.above, self.context, text);
        detect::scan(
            text,
            self.kinds,
            context,
            &mut self.tally.at(&Place::Text, slot, position),
        );
        self.line += 1;
        self.row += 1;
    }

    /// Looks at one value of a table.
    fn cell(&mut self, column: &Column, label: Label, value: &[u8]) {
        if !can_be_personal(value) {
            return;
        }
        let context = Context {
            label,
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

/// What is known of a line: a short one can have its label on the line above, as in
/// a form. Remembers this line for the next one.
fn below(above: &mut Vec<u8>, context: Context, text: &[u8]) -> Context {
    const LONGEST: usize = 48;
    let text = text.trim_ascii();
    if text.is_empty() {
        return context;
    }
    let is_short = text.len() <= LONGEST;
    let label = if is_short && !above.is_empty() && can_be_personal(text) {
        context.label.or(exact_label(above))
    } else {
        context.label
    };
    above.clear();
    if is_short {
        above.extend_from_slice(text);
    }
    Context { label, ..context }
}

/// Whether a value is long enough and has a digit or the sign of a mail address.
fn can_be_personal(value: &[u8]) -> bool {
    value.len() >= 7
        && value
            .iter()
            .any(|byte| byte.is_ascii_digit() || *byte == b'@')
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

#[cfg(test)]
mod tests;
