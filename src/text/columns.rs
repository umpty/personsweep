//! Files with columns: comma, semicolon, tab or pipe between the values, or one
//! value on each line below a name.

use std::io::{self, Read};

use super::Reader;
use super::table::{Row, Table, exact_label};
use crate::detect;
use crate::label::Label;
use crate::window::cut;

const SEPARATORS: &[u8] = b",;\t|";
/// Stands for no separator at all.
const NOTHING: u8 = 0;
/// Rows of the start that are looked at.
const MOST_ROWS: usize = 60;
/// Lines above the table, such as a title.
const MOST_TITLES: usize = 19;
/// A value in quotes that goes on longer is a quote without an end.
const LONGEST_VALUE: usize = 256 << 10;

/// How a file with columns is written.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Layout {
    separator: u8,
    columns: usize,
}

type Cells = Vec<Vec<u8>>;

impl Layout {
    /// Tells from the start of a file. A table has two columns or more, and the
    /// same number of them in nearly every row below its title.
    pub(super) fn of(sample: &[u8]) -> Option<Self> {
        SEPARATORS
            .iter()
            .filter_map(|separator| {
                let mut rows = rows(sample, *separator);
                let all = rows.len();
                rows.retain(|row| !is_drawn(row));
                let has_lines = *separator == b'|' && rows.len() < all;
                let columns =
                    most_common(rows.iter().map(Vec::len).filter(|columns| *columns > 1))?;
                let title = rows
                    .iter()
                    .take(MOST_TITLES)
                    .position(|row| row.len() == columns)?;
                let rows = &rows[title..];
                let same = rows.iter().filter(|row| row.len() == columns).count();
                // The line behind the table can say how many rows there are.
                // Where it is clear that this is a table, a value can go on in the next line.
                let has_names = rows[0]
                    .iter()
                    .any(|name| exact_label(name.trim_ascii()) != Label::None);
                let is_enough = same * 20 + 20 >= rows.len() * 19
                    || (has_lines || has_names) && same * 2 >= rows.len();
                let is_table = rows.len() >= 2 && same >= 2 && is_enough;
                (is_table && !is_code(rows, *separator)).then_some(Self {
                    separator: *separator,
                    columns,
                })
            })
            .max_by_key(|layout| layout.columns)
            .or_else(|| {
                is_list(sample).then_some(Self {
                    separator: NOTHING,
                    columns: 1,
                })
            })
    }
}

fn most_common(numbers: impl Iterator<Item = usize>) -> Option<usize> {
    let mut counts = std::collections::BTreeMap::new();
    for number in numbers {
        *counts.entry(number).or_insert(0) += 1;
    }
    counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .map(|(number, _)| number)
}

/// Whether there is one value on each line, below the name of what they are.
fn is_list(sample: &[u8]) -> bool {
    let rows = rows(sample, NOTHING);
    let Some(name) = rows
        .iter()
        .take(MOST_TITLES)
        .position(|row| is_name(&row[0]) && exact_label(row[0].trim_ascii()) != Label::None)
    else {
        return false;
    };
    let values = &rows[name + 1..];
    let is_value = |row: &&Cells| {
        let value = row[0].trim_ascii();
        value.len() <= 64
            && (value.contains(&b'@')
                || value.iter().filter(|byte| byte.is_ascii_digit()).count() >= 5)
    };
    // A form has other labels too.
    let is_label = |row: &&Cells| exact_label(row[0].trim_ascii()) != Label::None;
    !values.is_empty()
        && rows.iter().filter(is_label).count() == 1
        && values.iter().filter(is_value).count() * 2 >= values.len()
}

/// Whether there are only signs in it that the name of a column can have.
fn is_name(text: &[u8]) -> bool {
    text.iter()
        .all(|byte| byte.is_ascii_alphanumeric() || *byte >= 0x80 || b" _-./()\t".contains(byte))
}

/// A line of signs between the rows.
fn is_drawn(row: &Cells) -> bool {
    let is_sign = |byte: &u8| b"-=+: |".contains(byte);
    row[0].starts_with(b"-[ RECORD ")
        || row.iter().flatten().any(|byte| *byte == b'-') && row.iter().flatten().all(is_sign)
}

/// Lines of programs, logs and settings can have the same number of commas too.
fn is_code(rows: &[Cells], separator: u8) -> bool {
    const STARTS: [&[u8]; 7] = [b"{", b"[", b"<", b"(", b"INSERT ", b"//", b"/*"];
    // Settings whose lines start with a tab.
    if separator == b'\t' && rows.iter().all(|row| row[0].is_empty() || row.len() == 1) {
        return true;
    }
    let is_odd = |row: &&Cells| {
        let first = row[0].trim_ascii_start();
        let last = row.last().map_or(&[][..], |last| last.trim_ascii_end());
        // A list with a comma at the end of each line, and a time such as
        // `10:00:00,123` in front of a message.
        let is_list = separator != b'|' && row.len() == 2 && last.is_empty();
        let is_time = row.len() > 1
            && detect::is_time(&first[first.len().saturating_sub(8)..])
            && row[1].len() > 3
            && row[1].iter().take(3).all(u8::is_ascii_digit);
        is_list
            || is_time
            || last.ends_with(b"{")
            || STARTS.iter().any(|start| {
                first
                    .get(..start.len())
                    .is_some_and(|first| first.eq_ignore_ascii_case(start))
            })
    };
    rows.iter().filter(is_odd).count() * 4 > rows.len()
}

/// The values of the first rows. A last one that is not complete is left out.
fn rows(sample: &[u8], separator: u8) -> Vec<Cells> {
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
            _ if byte == separator && separator != NOTHING => row.push(std::mem::take(&mut value)),
            _ => value.push(byte),
        }
    }
    // The end of a small file does not need a line end.
    if !quoted
        && sample.len() < super::SAMPLE
        && rows.len() < MOST_ROWS
        && (!row.is_empty() || !value.is_empty())
    {
        row.push(value);
        rows.push(row);
    }
    rows
}

impl<R: Read> Reader<'_, R> {
    /// Reads rows until the end, or until a quote turns out to have no end.
    pub(super) fn columns(&mut self, layout: &Layout) -> io::Result<()> {
        let (mut table, mut row) = (Table::default(), Row::default());
        let (mut quoted, mut is_new) = (false, true);
        let mut lines = 0;
        loop {
            if self.window.ready().is_empty() {
                self.window.fill()?;
            }
            let ready = self.window.ready();
            // All up to the next sign belongs to the value.
            let plain = if quoted || layout.separator == NOTHING {
                memchr::memchr2(b'"', b'\n', ready)
            } else {
                memchr::memchr3(b'"', b'\n', layout.separator, ready)
            };
            let plain = plain.unwrap_or(ready.len());
            row.open().extend_from_slice(&ready[..plain]);
            is_new &= plain == 0;
            let sign = ready.get(plain).copied();
            let is_end = ready.is_empty();
            self.window.skip(plain);
            if row.open().len() - row.start() > LONGEST_VALUE && sign.is_none() {
                if quoted {
                    // The rest is read as lines, behind the one that is here.
                    if let Some(piece) = self.window.piece()? {
                        row.open().extend_from_slice(self.window.text(&piece));
                        self.window.finish(&piece);
                    }
                    row.end();
                    self.row(&mut table, &row);
                    self.line += lines + 1;
                    self.row += 1;
                    return Ok(());
                }
                let start = row.start();
                let length = start + cut(&row.open()[start..]);
                let rest = row.open().split_off(length);
                row.end();
                self.row(&mut table, &row);
                row.clear();
                *row.open() = rest;
            }
            match sign {
                None if !is_end => {}
                Some(b'"') => {
                    self.window.skip(1);
                    if is_new {
                        quoted = true;
                    } else if !quoted || self.window.next()? == Some(b'"') {
                        self.window.skip(usize::from(quoted));
                        row.open().push(b'"');
                    } else {
                        quoted = false;
                    }
                    is_new = false;
                }
                Some(b'\n') if quoted => {
                    self.window.skip(1);
                    row.open().push(b'\n');
                    lines += 1;
                }
                _ => {
                    self.window.skip(usize::from(!is_end));
                    row.end();
                    is_new = true;
                    let is_whole = sign != Some(layout.separator) || is_end;
                    if is_whole || row.is_full() {
                        self.row(&mut table, &row);
                        row.clear();
                    }
                    if is_whole {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_a_table_from_other_text() {
        for (sample, separator) in [
            ("id,bsn\n1,2\n", b','),
            ("id;name;x\r\n1;\"a;b\";3\r\n", b';'),
            ("1\ta\n2\tb\n", b'\t'),
            ("Members of May\n\nid;name\n1;x\n2;y\n3;z\n", b';'),
            ("sep=;\nid;name\n1;x\n2;y\n3;z\n", b';'),
            (
                " id | bsn \n----+-----\n  1 | x\n  2 | y\n(2 rows)\n\n",
                b'|',
            ),
            (
                "+----+---+\n| id | x |\n+----+---+\n| 1  | y |\n+----+---+\n",
                b'|',
            ),
            ("BSN\n999900055\n999900018\n", NOTHING),
        ] {
            assert_eq!(
                Layout::of(sample.as_bytes()).expect(sample).separator,
                separator,
                "{sample}"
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
            "phone\nrings all day\nand all night\n",
        ] {
            assert_eq!(Layout::of(sample.as_bytes()), None, "{sample}");
        }
    }
}
