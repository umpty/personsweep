//! Files with columns: comma, semicolon, tab or pipe between the values.

use std::io::{self, Read};

use super::{Column, Reader, strange};
use crate::detect::{self, Context, Hit, Sink};
use crate::kind::Kinds;
use crate::label::{self, Label};
use crate::window::{LONGEST_LINE, cut};

const SEPARATORS: &[u8] = b",;\t|";
/// Rows of the start that are looked at.
const MOST_ROWS: usize = 40;
/// A value in quotes that goes on longer is a quote without an end.
const LONGEST_VALUE: usize = 256 << 10;
const MOST_COLUMNS: usize = 4096;

/// How a file with columns is written.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Layout {
    separator: u8,
    /// The names in the first row, or nothing when that is a row like the others.
    names: Option<Vec<Option<String>>>,
    columns: usize,
}

type Row = Vec<Vec<u8>>;

impl Layout {
    /// Tells from the start of a file. A table has two columns or more, and the
    /// same number of them in every row.
    pub(super) fn of(sample: &[u8]) -> Option<Self> {
        SEPARATORS
            .iter()
            .filter_map(|separator| {
                let rows = rows(sample, *separator);
                let columns = rows.first()?.len();
                let same = rows.iter().filter(|row| row.len() == columns).count();
                let is_table = rows.len() >= 2 && columns >= 2 && same * 20 >= rows.len() * 19;
                (is_table && !is_code(&rows)).then(|| Self {
                    separator: *separator,
                    names: names(&rows),
                    columns,
                })
            })
            .max_by_key(|layout| layout.columns)
    }
}

/// Lines of programs, logs and settings can have the same number of commas too.
fn is_code(rows: &[Row]) -> bool {
    const STARTS: [&[u8]; 7] = [b"{", b"[", b"<", b"(", b"INSERT ", b"//", b"/*"];
    let is_odd = |row: &&Row| {
        let first = row[0].trim_ascii_start();
        let last = row.last().map_or(&[][..], |last| last.trim_ascii_end());
        // A list with a comma at the end of each line, and a time such as
        // `10:00:00,123` in front of a message.
        let is_list = row.len() == 2 && last.is_empty();
        let is_time = detect::is_time(&first[first.len().saturating_sub(8)..])
            && row[1].iter().take(3).all(u8::is_ascii_digit)
            && row[1].len() > 3;
        is_list
            || is_time
            || last.ends_with(b"{")
            || STARTS.iter().any(|start| first.starts_with(start))
    };
    rows.iter().filter(is_odd).count() * 4 > rows.len()
}

/// The values of the first rows. A last one that is not complete is left out.
fn rows(sample: &[u8], separator: u8) -> Vec<Row> {
    let (mut rows, mut row, mut value) = (Vec::new(), Vec::new(), Vec::new());
    let (mut quoted, mut at) = (false, 0);
    while at < sample.len() && rows.len() < MOST_ROWS {
        let byte = sample[at];
        at += 1;
        match byte {
            b'"' if quoted && sample.get(at) == Some(&b'"') => {
                value.push(b'"');
                at += 1;
            }
            b'"' if quoted => quoted = false,
            b'"' if value.is_empty() => quoted = true,
            _ if quoted => value.push(byte),
            b'\n' => {
                if value.last() == Some(&b'\r') {
                    value.pop();
                }
                row.push(std::mem::take(&mut value));
                let row = std::mem::take(&mut row);
                if row.len() > 1 || !row[0].is_empty() {
                    rows.push(row);
                }
            }
            _ if byte == separator => row.push(std::mem::take(&mut value)),
            _ => value.push(byte),
        }
    }
    // The end of a small file does not need a line end.
    if !quoted && sample.len() < super::SAMPLE && !row.is_empty() && rows.len() < MOST_ROWS {
        row.push(value);
        rows.push(row);
    }
    rows
}

/// The names of the columns, when the first row has names. One that is neither
/// a known label nor written as programs write names can be that of a person,
/// and is left out.
fn names(rows: &[Row]) -> Option<Vec<Option<String>>> {
    let first = &rows[0];
    let is_value = |name: &Vec<u8>| {
        let digits = name.iter().filter(|byte| byte.is_ascii_digit()).count();
        name.len() > 64 || digits > 4 || name.contains(&b'@') || holds_anything(name)
    };
    let is_label = |name: &Vec<u8>| label::of_name(name) != Label::None;
    let is_heading = first.iter().any(is_label) || rows[1..].iter().any(|row| differs(first, row));
    if first.iter().any(is_value) || !is_heading {
        return None;
    }
    let shown = |name: &Vec<u8>| {
        (is_label(name) || is_identifier(name))
            .then(|| String::from_utf8_lossy(name).trim().to_owned())
    };
    Some(first.iter().map(shown).collect())
}

/// A name as programs write it: no spaces, no capital in front.
fn is_identifier(name: &[u8]) -> bool {
    let is_part = |byte: &u8| byte.is_ascii_alphanumeric() || b"_-.".contains(byte);
    !name.is_empty() && !name[0].is_ascii_uppercase() && name.iter().all(is_part)
}

/// Whether a row has numbers where the first one has words.
fn differs(first: &Row, row: &Row) -> bool {
    let is_number = |value: &Vec<u8>| value.iter().any(u8::is_ascii_digit);
    first
        .iter()
        .zip(row)
        .any(|(name, value)| !is_number(name) && is_number(value))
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

impl<R: Read> Reader<'_, R> {
    /// Reads rows until the end, or until a quote turns out to have no end.
    pub(super) fn columns(&mut self, layout: &Layout) -> io::Result<()> {
        let mut columns: Vec<Column> = Vec::new();
        let name = |at: usize| {
            layout
                .names
                .as_ref()
                .and_then(|names| names.get(at)?.as_deref())
        };
        let mut value = Vec::new();
        let (mut number, mut quoted, mut is_new) = (0, false, true);
        let mut lines = 0;
        loop {
            if self.window.ready().is_empty() {
                self.window.fill()?;
            }
            let ready = self.window.ready();
            // All up to the next sign belongs to the value.
            let plain = if quoted {
                memchr::memchr2(b'"', b'\n', ready)
            } else {
                memchr::memchr3(b'"', b'\n', layout.separator, ready)
            };
            let plain = plain.unwrap_or(ready.len());
            value.extend_from_slice(&ready[..plain]);
            is_new &= plain == 0;
            let sign = ready.get(plain).copied();
            let is_end = ready.is_empty();
            self.window.skip(plain);
            while columns.len() <= number {
                columns.push(Column::new(None, name(columns.len()), columns.len()));
            }
            if quoted && value.len() > LONGEST_VALUE {
                self.flush(&columns[number], &mut value);
                self.line += lines;
                self.row += 1;
                return Ok(());
            }
            match sign {
                None if !is_end => {
                    if value.len() > LONGEST_LINE {
                        let rest = value.split_off(cut(&value));
                        self.flush(&columns[number], &mut value);
                        value = rest;
                    }
                }
                Some(b'"') => {
                    self.window.skip(1);
                    if is_new {
                        quoted = true;
                    } else if !quoted || self.window.next()? == Some(b'"') {
                        self.window.skip(usize::from(quoted));
                        value.push(b'"');
                    } else {
                        quoted = false;
                    }
                    is_new = false;
                }
                Some(b'\n') if quoted => {
                    self.window.skip(1);
                    value.push(b'\n');
                    lines += 1;
                }
                _ => {
                    self.window.skip(usize::from(!is_end));
                    self.flush(&columns[number], &mut value);
                    is_new = true;
                    if sign == Some(layout.separator) {
                        number = (number + 1).min(MOST_COLUMNS);
                    } else {
                        number = 0;
                        self.row += 1;
                        self.line += lines + 1;
                        lines = 0;
                    }
                    if is_end {
                        return Ok(());
                    }
                }
            }
        }
    }

    fn flush(&mut self, column: &Column, value: &mut Vec<u8>) {
        self.strange += strange(value);
        self.cell(column, value);
        value.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names_of(sample: &str) -> Option<Vec<Option<String>>> {
        Layout::of(sample.as_bytes()).and_then(|layout| layout.names)
    }

    #[test]
    fn knows_a_table_from_other_text() {
        for (sample, separator) in [
            ("id,bsn\n1,2\n", b','),
            ("id;name;x\r\n1;\"a;b\";3\r\n", b';'),
            ("1\ta\n2\tb\n", b'\t'),
        ] {
            assert_eq!(
                Layout::of(sample.as_bytes()).expect(sample).separator,
                separator
            );
        }
        for sample in [
            "",
            "one line, with a comma",
            "Dear all,\n\nplease read this, and that, twice.\n",
            "{\"a\": 1, \"b\": 2}\n{\"a\": 3, \"b\": 4}\n",
            "2026-05-01 10:00:00,123 INFO start\n2026-05-01 10:00:01,456 INFO stop\n",
            "  \"one\",\n  \"two\",\n  \"three\",\n",
            "INSERT INTO a VALUES (1, 2);\nINSERT INTO a VALUES (3, 4);\n",
        ] {
            assert_eq!(Layout::of(sample.as_bytes()), None, "{sample}");
        }
    }

    #[test]
    fn a_first_row_with_values_is_never_shown() {
        assert_eq!(
            names_of("Zork Quibble,ada@made-up-mail.eu\nAda Kestrel,zork@made-up-mail.eu\n"),
            None
        );
        assert_eq!(
            names_of("Zork Quibble,Mossville\nAda Kestrel,Mossville\n"),
            None
        );
        // Not known to be a heading, so the name in it is not shown.
        assert_eq!(
            names_of("Zork Quibble,note\nAda Kestrel,12\n"),
            Some(vec![None, Some("note".into())])
        );
        assert_eq!(
            names_of("BSN,E-mail\n1,2\n"),
            Some(vec![Some("BSN".into()), Some("E-mail".into())])
        );
    }
}
