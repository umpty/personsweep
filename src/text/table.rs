//! Rows with values, wherever they come from: files with columns, spreadsheets
//! and tables in documents. The first row that has names gives them their labels.

use std::io::Read;

use super::characters::decoded;
use super::{Column, Reader, can_be_personal};
use crate::detect::{self, Context, Hit, Sink};
use crate::kind::Kinds;
use crate::label::{self, Label};

/// How far down the names of the columns are looked for, below a title.
const LOWEST_HEADING: usize = 20;
const MOST_COLUMNS: usize = 4096;
const LONGEST_NAME: usize = 64;
const LARGEST_ROW: usize = 4 << 20;

/// The values of one row. They stand behind each other in one buffer.
#[derive(Default)]
pub(super) struct Row {
    text: Vec<u8>,
    ends: Vec<usize>,
}

impl Row {
    pub(super) fn push(&mut self, value: &[u8]) {
        self.text.extend_from_slice(value);
        self.end();
    }

    /// The value that is written at this moment.
    pub(super) fn open(&mut self) -> &mut Vec<u8> {
        &mut self.text
    }

    pub(super) fn end(&mut self) {
        self.ends.push(self.text.len());
    }

    /// Where the open value starts.
    pub(super) fn start(&self) -> usize {
        self.ends.last().copied().unwrap_or(0)
    }

    /// Fills up to a column that comes later, because the ones before it are empty.
    pub(super) fn skip_to(&mut self, number: usize) {
        while self.ends.len() < number.min(MOST_COLUMNS) {
            self.end();
        }
    }

    pub(super) fn clear(&mut self) {
        self.text.clear();
        self.ends.clear();
    }

    /// Whether it is larger than any row, so that it has to be looked at in parts.
    pub(super) fn is_full(&self) -> bool {
        self.text.len() > LARGEST_ROW || self.ends.len() > 4 * MOST_COLUMNS
    }

    pub(super) fn values(&self) -> impl Iterator<Item = &[u8]> {
        let starts = std::iter::once(0).chain(self.ends.iter().copied());
        starts
            .zip(&self.ends)
            .map(|(start, end)| self.text[start..*end].trim_ascii())
    }
}

/// What is known of the columns up to now.
#[derive(Default)]
pub(super) struct Table {
    columns: Vec<Column>,
    seen: usize,
    has_heading: bool,
}

impl<R: Read> Reader<'_, R> {
    /// Looks at the values of one row, or takes the names from it.
    pub(super) fn row(&mut self, table: &mut Table, row: &Row) {
        if is_border(row) {
            return;
        }
        if row.values().all(<[u8]>::is_empty) {
            // Behind an empty row another table can start.
            table.has_heading = false;
            table.seen = 0;
            return;
        }
        table.seen += 1;
        let first = !table.has_heading && table.seen <= LOWEST_HEADING;
        if first && is_heading(row, table.seen == 1) {
            table.has_heading = true;
            let column =
                |(at, name): (usize, &[u8])| Column::new(None, shown_name(name).as_deref(), at);
            table.columns = row
                .values()
                .take(MOST_COLUMNS)
                .enumerate()
                .map(column)
                .collect();
            return;
        }
        let mut before: &[u8] = b"";
        for (at, value) in row.values().enumerate() {
            let at = at.min(MOST_COLUMNS);
            while table.columns.len() <= at {
                let number = table.columns.len();
                table.columns.push(Column::new(None, None, number));
            }
            if can_be_personal(value) {
                // `BSN;999900055` has the name next to the value and not above it.
                let column = &table.columns[at];
                let label = column.label.or(exact_label(before));
                self.cell(column, label, value);
            }
            before = value;
        }
    }
}

/// Lines that are drawn between the rows, as in `----+----`.
fn is_border(row: &Row) -> bool {
    let mut has_line = false;
    let all = row.values().flatten().all(|byte| {
        has_line |= matches!(byte, b'-' | b'=');
        matches!(byte, b'-' | b'=' | b'+' | b':' | b' ' | b'|')
    });
    all && has_line
}

/// The label of a value that is nothing but a label.
pub(super) fn exact_label(value: &[u8]) -> Label {
    let value = heading(value);
    let is_short = value.len() <= LONGEST_NAME && !value.is_empty();
    // A name is words, and a colon behind them. Code has more signs.
    let is_code = |byte: &u8| b"{}[]()<>\"'`=;:\\".contains(byte);
    let body = value.strip_suffix(b":").unwrap_or(value);
    if !is_short
        || value.iter().any(u8::is_ascii_digit)
        || value.contains(&b'@')
        || body.iter().any(is_code)
    {
        return Label::None;
    }
    match label::of_name(value) {
        label @ Label::Is(_) => label,
        _ => Label::None,
    }
}

/// What a name says without what programs and people put round it, as in `[bsn]`,
/// `BSN (9 cijfers)` and `Telefoon 1`.
fn heading(value: &[u8]) -> &[u8] {
    let mut value = value.trim_ascii();
    if let Some(inner) = value
        .strip_prefix(b"[")
        .and_then(|inner| inner.strip_suffix(b"]"))
    {
        value = inner.trim_ascii();
    }
    if let Some(open) = value.iter().position(|byte| *byte == b'(')
        && value.ends_with(b")")
        && open > 0
        && value[..open].ends_with(b" ")
    {
        value = value[..open].trim_ascii_end();
    }
    let digits = value
        .iter()
        .rev()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digits > 0 && digits <= 2 && value[..value.len() - digits].ends_with(b" ") {
        value = value[..value.len() - digits].trim_ascii_end();
    }
    value
}

/// Whether a row has names: at least one that is known, or only such as programs
/// write when it is the first one. No value of a person can be in it.
fn is_heading(row: &Row, is_first: bool) -> bool {
    let is_value = |name: &[u8]| {
        let digits = name.iter().filter(|byte| byte.is_ascii_digit()).count();
        name.len() > LONGEST_NAME || digits > 4 || holds_anything(name)
    };
    let mut names = row.values().filter(|name| !name.is_empty()).peekable();
    if names.peek().is_none() || row.values().any(is_value) {
        return false;
    }
    let has_label = row.values().any(|name| exact_label(name) != Label::None);
    let is_named = |name: &[u8]| is_identifier(name) && !name.iter().all(u8::is_ascii_digit);
    has_label || is_first && names.all(is_named)
}

/// The name of a column when it can be shown: a known label, or one that programs
/// write. Others can be the name of a person in a file without a heading.
fn shown_name(name: &[u8]) -> Option<String> {
    let is_known = label::of_name(name) != Label::None || is_identifier(name);
    is_known.then(|| decoded(name))
}

/// A name as programs write it: no spaces, no capital in front.
fn is_identifier(name: &[u8]) -> bool {
    let is_part = |byte: &u8| byte.is_ascii_alphanumeric() || b"_-.".contains(byte);
    !name.is_empty() && !name[0].is_ascii_uppercase() && name.iter().all(is_part)
}

fn holds_anything(text: &[u8]) -> bool {
    struct Any(bool);
    impl Sink for Any {
        fn hit(&mut self, _: Hit) {
            self.0 = true;
        }
        fn counted(&mut self, _: Kinds, _: Kinds, _: &[u8], _: usize) {}
    }
    let mut any = Any(false);
    detect::scan(text, Kinds::all(), Context::TEXT, &mut any);
    any.0
}
