//! Documents and spreadsheets that are written in XML, such as those of Word and
//! Excel. Every change of the letters starts a new tag there, also in the middle
//! of a number, and the values of a spreadsheet stand in cells.

use std::io::{self, Read};

use super::Reader;
use super::characters::Characters;
use super::table::{Row, Table};
use crate::detect::Context;
use crate::finding::{Slot, Tally};
use crate::kind::Kinds;
use crate::memory::{Lease, Share};
use crate::window::cut;

/// A longer tag or entity is not one.
const LONGEST_TAG: usize = 256 << 10;
const LONGEST_ENTITY: usize = 10;
/// A paragraph or a value that is longer is looked at in pieces.
const LONGEST_TEXT: usize = 1 << 20;
/// How often a value counts that a spreadsheet writes once for many cells.
const MOST_REPEATED: usize = 4096;
/// Tables inside the cells of others.
const DEEPEST: usize = 256;

/// What a file inside a document is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Document {
    /// Paragraphs, and tables between them.
    Text,
    /// The rows of a spreadsheet of Excel.
    Sheet,
}

impl Document {
    /// Tells from the name of a file in an archive.
    pub(crate) fn of(name: &[u8]) -> Option<Self> {
        let name = plain_name(name);
        let name = str::from_utf8(&name).ok()?.strip_suffix(".xml")?;
        if name.starts_with("xl/worksheets/") {
            return Some(Self::Sheet);
        }
        let starts = [
            "word/",
            "ppt/",
            "xl/comments",
            "xl/threadedcomments/",
            "xl/drawings/",
            "xl/tables/",
            "xl/sharedstrings",
        ];
        let is_text = matches!(name, "content" | "styles")
            || starts.iter().any(|start| name.starts_with(start));
        is_text.then_some(Self::Text)
    }
}

/// Programs differ in the capitals and the first slash of these names.
fn plain_name(name: &[u8]) -> Vec<u8> {
    let name = name.strip_prefix(b"/").unwrap_or(name);
    name.iter()
        .map(|byte| {
            if *byte == b'\\' {
                b'/'
            } else {
                byte.to_ascii_lowercase()
            }
        })
        .collect()
}

/// Whether an archive with this file in it is a spreadsheet of Excel.
pub(crate) fn is_workbook(name: &[u8]) -> bool {
    plain_name(name) == b"xl/workbook.xml"
}

/// The texts of a spreadsheet, which its cells name by their number.
#[derive(Default)]
pub(crate) struct Strings {
    text: Vec<u8>,
    ends: Vec<usize>,
    used: Vec<bool>,
    lease: Option<Lease>,
}

impl Strings {
    /// Whether the file with this name in a spreadsheet has them.
    pub(crate) fn is_name(name: &[u8]) -> bool {
        plain_name(name) == b"xl/sharedstrings.xml"
    }

    /// Reads all of them, or fails when they are too large to keep.
    pub(crate) fn read(inner: impl Read, share: &Share) -> io::Result<Self> {
        let mut strings = Self::default();
        let mut lease = share.nothing();
        let mut markup = Markup::new(inner);
        let (mut is_inside, mut is_hidden) = (false, false);
        while let Some(event) = markup.next()? {
            match event {
                Event::Open(tag) if name(tag) == b"si" => is_inside = true,
                Event::Close(b"si") => {
                    lease.grow(18)?;
                    strings.ends.push(strings.text.len());
                    is_inside = false;
                }
                Event::Open(tag) if name(tag) == b"rPh" => is_hidden = true,
                Event::Close(b"rPh") => is_hidden = false,
                Event::Text(text) if is_inside && !is_hidden => {
                    // Twice, because a list that grows is copied.
                    lease.grow(text.len() as u64 * 2)?;
                    strings.text.extend_from_slice(text);
                }
                _ => {}
            }
        }
        strings.used = vec![false; strings.ends.len()];
        strings.lease = Some(lease);
        Ok(strings)
    }

    pub(crate) fn has_any(&self) -> bool {
        !self.ends.is_empty()
    }

    /// The text with this number, which is then in a cell.
    fn take(&mut self, number: usize) -> Option<&[u8]> {
        *self.used.get_mut(number)? = true;
        self.get(number)
    }

    fn get(&self, number: usize) -> Option<&[u8]> {
        let end = *self.ends.get(number)?;
        let start = number.checked_sub(1).map_or(0, |before| self.ends[before]);
        Some(&self.text[start..end])
    }

    /// Texts that no cell shows are still in the file.
    pub(crate) fn unused(&self) -> impl Iterator<Item = &[u8]> {
        let numbers = (0..self.ends.len()).filter(|number| !self.used[*number]);
        numbers.filter_map(|number| self.get(number))
    }
}

enum Event<'text> {
    /// The tag with all that it says about itself.
    Open(&'text [u8]),
    /// The name without the part in front of its colon.
    Close(&'text [u8]),
    Text(&'text [u8]),
}

/// Reads tags and the text between them.
struct Markup<R> {
    inner: R,
    block: Vec<u8>,
    at: usize,
    /// The text or the tag that is given.
    held: Vec<u8>,
    is_done: bool,
    /// Whether the tag that was opened closes itself.
    closes: bool,
}

impl<R: Read> Markup<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            block: Vec::new(),
            at: 0,
            held: Vec::new(),
            is_done: false,
            closes: false,
        }
    }

    fn fill(&mut self) -> io::Result<bool> {
        if self.at == self.block.len() && !self.is_done {
            self.block.resize(64 << 10, 0);
            self.at = 0;
            let count = self.inner.read(&mut self.block);
            self.block
                .truncate(count.as_ref().map_or(0, |count| *count));
            self.is_done = count? == 0;
        }
        Ok(!self.is_done)
    }

    /// The text up to the next tag, or the tag.
    fn next(&mut self) -> io::Result<Option<Event<'_>>> {
        if std::mem::take(&mut self.closes) {
            return Ok(Some(Event::Close(name(&self.held))));
        }
        self.held.clear();
        if !self.fill()? {
            return Ok(None);
        }
        if self.block[self.at] == b'<' {
            self.at += 1;
            let mut quote = None;
            while self.fill()? && self.held.len() < LONGEST_TAG {
                let byte = self.block[self.at];
                self.at += 1;
                match (byte, quote) {
                    (b'>', None) => {
                        return Ok(Some(self.tag()));
                    }
                    (b'"' | b'\'', None) => quote = Some(byte),
                    (byte, Some(open)) if byte == open => quote = None,
                    _ => {}
                }
                self.held.push(byte);
                let end: &[u8] = match &self.held[..] {
                    b"!--" => b"--",
                    b"![CDATA[" => b"]]",
                    _ => continue,
                };
                return self.plain(end);
            }
            // Not a tag after all.
            return Ok(Some(Event::Text(&self.held)));
        }
        while self.fill()? && self.held.len() < LONGEST_TEXT {
            let rest = &self.block[self.at..];
            let length = memchr::memchr(b'<', rest).unwrap_or(rest.len());
            self.held.extend_from_slice(&rest[..length]);
            self.at += length;
            if self.at < self.block.len() {
                break;
            }
        }
        unescape(&mut self.held);
        Ok(Some(Event::Text(&self.held)))
    }

    /// A comment, or text without entities, up to its own end.
    fn plain(&mut self, end: &[u8]) -> io::Result<Option<Event<'_>>> {
        self.held.clear();
        while self.fill()? && self.held.len() < LONGEST_TEXT {
            let byte = self.block[self.at];
            self.at += 1;
            if byte == b'>' && self.held.ends_with(end) {
                self.held.truncate(self.held.len() - end.len());
                break;
            }
            self.held.push(byte);
        }
        Ok(Some(Event::Text(&self.held)))
    }

    fn tag(&mut self) -> Event<'_> {
        self.closes = self.held.last() == Some(&b'/');
        match self.held.first() {
            Some(b'/') => {
                self.closes = false;
                Event::Close(name(&self.held[1..]))
            }
            _ => Event::Open(&self.held),
        }
    }
}

fn name(tag: &[u8]) -> &[u8] {
    let end = tag
        .iter()
        .position(|byte| byte.is_ascii_whitespace() || *byte == b'/')
        .unwrap_or(tag.len());
    local(&tag[..end])
}

fn local(name: &[u8]) -> &[u8] {
    memchr::memchr(b':', name).map_or(name, |colon| &name[colon + 1..])
}

/// The value of something that a tag says about itself.
fn attribute<'tag>(tag: &'tag [u8], key: &[u8]) -> Option<&'tag [u8]> {
    attributes(tag)
        .find(|(name, _)| *name == key)
        .map(|(_, value)| value)
}

fn attributes(tag: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut rest = tag;
    std::iter::from_fn(move || {
        let equals = memchr::memchr(b'=', rest)?;
        let start = rest[..equals]
            .iter()
            .rposition(u8::is_ascii_whitespace)
            .map_or(0, |space| space + 1);
        let key = local(&rest[start..equals]);
        let quote = *rest.get(equals + 1)?;
        let value = &rest[equals + 2..];
        let end = memchr::memchr(quote, value)?;
        rest = &value[end + 1..];
        Some((key, &value[..end]))
    })
}

/// Puts the characters in the place of their names, such as `&amp;`.
fn unescape(text: &mut Vec<u8>) {
    let Some(first) = memchr::memchr(b'&', text) else {
        return;
    };
    let whole = std::mem::take(text);
    text.extend_from_slice(&whole[..first]);
    let mut rest = &whole[first..];
    while let Some(start) = memchr::memchr(b'&', rest) {
        text.extend_from_slice(&rest[..start]);
        rest = &rest[start..];
        let end = rest
            .iter()
            .take(LONGEST_ENTITY + 2)
            .position(|byte| *byte == b';');
        if let Some((end, character)) = end.and_then(|end| Some((end, entity(&rest[1..end])?))) {
            text.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
            rest = &rest[end + 1..];
        } else {
            text.push(b'&');
            rest = &rest[1..];
        }
    }
    text.extend_from_slice(rest);
}

fn entity(name: &[u8]) -> Option<char> {
    let name = str::from_utf8(name).ok()?;
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(digits) => u32::from_str_radix(digits, 16),
                None => number.parse(),
            };
            char::from_u32(code.ok()?)
        }
    }
}

/// What a text is read for.
pub(crate) struct Scope<'tally> {
    pub kinds: Kinds,
    pub context: Context,
    pub tally: &'tally mut Tally,
}

impl<'tally> Scope<'tally> {
    fn reader(self) -> Reader<'tally, io::Empty> {
        Reader::new(io::empty(), 0, self.kinds, self.context, self.tally)
    }
}

/// A table in a document, which can stand inside a cell of another one.
#[derive(Default)]
struct Frame {
    table: Table,
    row: Row,
    /// The text of the cell that is open.
    cell: Option<Vec<u8>>,
    /// How many columns the cell stands for.
    width: usize,
    /// Whether the value was in the tag, and the text is only how it is shown.
    is_said: bool,
}

/// Reads a document with paragraphs and tables. Returns how many bytes were in
/// parts that are not text.
pub(crate) fn read_document(inner: impl Read, scope: Scope<'_>) -> io::Result<u64> {
    let mut markup = Markup::new(Characters::new(inner, 0));
    let mut reader = scope.reader();
    let slot = Slot::default();
    let mut frames: Vec<Frame> = Vec::new();
    let mut paragraph = Vec::new();
    while let Some(event) = markup.next()? {
        match event {
            Event::Open(tag) => {
                for (_, value) in attributes(tag).filter(|(key, _)| is_said(key)) {
                    let mut value = value.to_vec();
                    unescape(&mut value);
                    reader.aside(&slot, &value);
                }
                match name(tag) {
                    b"tbl" | b"table" if frames.len() < DEEPEST => frames.push(Frame::default()),
                    b"tc" | b"table-cell" | b"covered-table-cell" => {
                        if let Some(frame) = frames.last_mut() {
                            frame.open(tag);
                        }
                    }
                    b"tab" | b"s" => open_text(&mut frames, &mut paragraph).push(b' '),
                    b"noBreakHyphen" => open_text(&mut frames, &mut paragraph).push(b'-'),
                    b"br" | b"cr" | b"line-break" => {
                        reader.end_paragraph(&slot, &mut frames, &mut paragraph);
                    }
                    _ => {}
                }
            }
            Event::Close(name) => match name {
                b"p" | b"h" | b"si" | b"instrText" => {
                    reader.end_paragraph(&slot, &mut frames, &mut paragraph);
                }
                b"tc" | b"table-cell" | b"covered-table-cell" => {
                    if let Some(frame) = frames.last_mut() {
                        frame.close();
                        if frame.row.is_full() {
                            reader.row(&mut frame.table, &frame.row);
                            frame.row.clear();
                        }
                    }
                }
                b"tr" | b"table-row" => {
                    if let Some(frame) = frames.last_mut() {
                        reader.row(&mut frame.table, &frame.row);
                        frame.row.clear();
                        reader.line += 1;
                        reader.row += 1;
                    }
                }
                b"tbl" | b"table" => {
                    frames.pop();
                }
                _ => {}
            },
            Event::Text(text) => {
                let open = open_text(&mut frames, &mut paragraph);
                open.extend_from_slice(text);
                if open.len() > LONGEST_TEXT {
                    let rest = open.split_off(cut(open));
                    let whole = std::mem::replace(open, rest);
                    reader.line(&slot, &whole);
                }
            }
        }
    }
    reader.line(&slot, &paragraph);
    markup.inner.finish()
}

/// What a tag can say in words, such as the description of a picture.
fn is_said(key: &[u8]) -> bool {
    matches!(
        key,
        b"descr"
            | b"title"
            | b"author"
            | b"alt"
            | b"tooltip"
            | b"display"
            | b"href"
            | b"displayName"
    )
}

fn open_text<'open>(
    frames: &'open mut [Frame],
    paragraph: &'open mut Vec<u8>,
) -> &'open mut Vec<u8> {
    match frames.last_mut().and_then(|frame| frame.cell.as_mut()) {
        Some(cell) => cell,
        None => paragraph,
    }
}

impl Frame {
    fn open(&mut self, tag: &[u8]) {
        let number =
            |key| attribute(tag, key).and_then(|value| str::from_utf8(value).ok()?.parse().ok());
        self.width = number(b"number-columns-repeated").unwrap_or(1);
        let is_text = attribute(tag, b"value-type").is_none_or(|kind| kind == b"string");
        let value = attribute(tag, b"value").filter(|_| !is_text);
        self.is_said = value.is_some();
        self.cell = Some(value.map_or_else(Vec::new, plain_number));
    }

    fn close(&mut self) {
        let mut cell = self.cell.take().unwrap_or_default();
        if self.is_said {
            cell.truncate(memchr::memchr(b' ', &cell).unwrap_or(cell.len()));
        }
        self.row.push(&cell);
        let is_short = cell.len() <= 64;
        for _ in 1..self.width.min(if is_short { MOST_REPEATED } else { 1 }) {
            self.row.push(&cell);
        }
    }
}

/// A value of a spreadsheet without the power of ten that a long one is written
/// with. What is shown behind it is told apart by a space.
fn plain_number(value: &[u8]) -> Vec<u8> {
    let mut plain = expanded(value).unwrap_or_else(|| value.to_vec());
    plain.push(b' ');
    plain
}

/// `6.12345678E8` as `612345678`, when it is a whole number.
fn expanded(value: &[u8]) -> Option<Vec<u8>> {
    let text = str::from_utf8(value).ok()?;
    let (digits, power) = text.split_once(['E', 'e'])?;
    let power: usize = power.trim_start_matches('+').parse().ok()?;
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    let is_number = whole
        .bytes()
        .chain(part.bytes())
        .all(|byte| byte.is_ascii_digit());
    (is_number && part.len() <= power && power < 20).then(|| {
        let zeros = std::iter::repeat_n(b'0', power - part.len());
        whole.bytes().chain(part.bytes()).chain(zeros).collect()
    })
}

/// What a value in a cell of Excel is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Value {
    None,
    Plain,
    /// The number of a text in the list.
    Listed,
}

/// Reads the rows of a spreadsheet of Excel. Returns how many bytes were in parts
/// that are not text.
pub(crate) fn read_sheet(
    inner: impl Read,
    strings: &mut Strings,
    scope: Scope<'_>,
) -> io::Result<u64> {
    let mut markup = Markup::new(Characters::new(inner, 0));
    let mut reader = scope.reader();
    let slot = Slot::default();
    let (mut table, mut row) = (Table::default(), Row::default());
    let (mut kind, mut is_open, mut is_hidden) = (Value::None, false, false);
    let mut value = Vec::new();
    while let Some(event) = markup.next()? {
        match event {
            Event::Open(tag) => match name(tag) {
                b"row" => {
                    let number = attribute(tag, b"r")
                        .and_then(|number| str::from_utf8(number).ok()?.parse().ok());
                    let next = number.unwrap_or(reader.line);
                    if next > reader.row + 1 {
                        // Rows without anything are left out of the file.
                        reader.row(&mut table, &Row::default());
                    }
                    (reader.line, reader.row) = (next, next);
                }
                b"c" => {
                    row.skip_to(attribute(tag, b"r").map_or(0, column_number));
                    let is_listed = attribute(tag, b"t") == Some(b"s");
                    kind = if is_listed {
                        Value::Listed
                    } else {
                        Value::Plain
                    };
                    value.clear();
                }
                b"v" | b"t" => is_open = true,
                b"rPh" => is_hidden = true,
                b"hyperlink" => {
                    for (_, said) in attributes(tag).filter(|(key, _)| is_said(key)) {
                        reader.aside(&slot, said);
                    }
                }
                _ => {}
            },
            Event::Close(name) => match name {
                b"v" | b"t" => is_open = false,
                b"rPh" => is_hidden = false,
                b"c" => {
                    let listed = || str::from_utf8(&value).ok()?.trim().parse().ok();
                    match kind {
                        Value::Listed => row.push(
                            listed()
                                .and_then(|number| strings.take(number))
                                .unwrap_or_default(),
                        ),
                        _ => row.push(expanded(&value).as_deref().unwrap_or(&value)),
                    }
                    if row.is_full() {
                        reader.row(&mut table, &row);
                        row.clear();
                    }
                    kind = Value::None;
                    value.clear();
                }
                b"row" => {
                    reader.row(&mut table, &row);
                    row.clear();
                }
                _ => {}
            },
            Event::Text(_) if is_hidden => {}
            Event::Text(text) if is_open && kind != Value::None => {
                value.extend_from_slice(text);
                if value.len() > LONGEST_TEXT {
                    reader.aside(&slot, &value);
                    value.clear();
                }
            }
            // A formula, or the text of a header.
            Event::Text(text) => reader.aside(&slot, text),
        }
    }
    markup.inner.finish()
}

/// The column of a cell such as `AB12`, counted from zero.
fn column_number(cell: &[u8]) -> usize {
    let letters = cell
        .iter()
        .take(4)
        .take_while(|byte| byte.is_ascii_uppercase());
    letters
        .fold(0, |sum, byte| sum * 26 + usize::from(byte - b'A') + 1)
        .saturating_sub(1)
}

impl Reader<'_, io::Empty> {
    /// Looks at a text that is on no line of its own.
    fn aside(&mut self, slot: &Slot, text: &[u8]) {
        let (line, row) = (self.line, self.row);
        self.line(slot, text);
        (self.line, self.row) = (line, row);
    }

    fn end_paragraph(&mut self, slot: &Slot, frames: &mut [Frame], paragraph: &mut Vec<u8>) {
        if let Some(cell) = frames.last_mut().and_then(|frame| frame.cell.as_mut()) {
            cell.push(b'\n');
        } else {
            self.line(slot, paragraph);
            paragraph.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(xml: &str) -> Vec<String> {
        let mut markup = Markup::new(xml.as_bytes());
        let mut texts = Vec::new();
        while let Some(event) = markup.next().unwrap() {
            let (sign, text) = match event {
                Event::Open(tag) => ("<", name(tag)),
                Event::Close(name) => (">", name),
                Event::Text(text) => ("", text),
            };
            texts.push(format!("{sign}{}", String::from_utf8_lossy(text)));
        }
        texts
    }

    #[test]
    fn tags_and_texts_are_told_apart() {
        assert_eq!(
            texts("<w:p a=\"1>2\"/>1 &amp; 2&#45;3 &nope;"),
            ["<p", ">p", "1 & 2-3 &nope;"]
        );
        assert_eq!(texts("a <b"), ["a ", "b"]);
    }

    #[test]
    fn numbers_and_places_of_cells_are_understood() {
        assert_eq!(
            (
                column_number(b"A1"),
                column_number(b"AB12"),
                column_number(b"")
            ),
            (0, 27, 0)
        );
        assert_eq!(
            expanded(b"9.99900055E8").as_deref(),
            Some(&b"999900055"[..])
        );
        assert_eq!((expanded(b"1.5E0"), expanded(b"12")), (None, None));
        assert_eq!(
            attribute(b"x:cell a='1' office:value=\"2\"", b"value"),
            Some(&b"2"[..])
        );
    }

    #[test]
    fn knows_the_files_of_documents() {
        assert_eq!(Document::of(b"word/document.xml"), Some(Document::Text));
        assert_eq!(Document::of(b"content.xml"), Some(Document::Text));
        assert_eq!(
            Document::of(b"xl/worksheets/sheet1.xml"),
            Some(Document::Sheet)
        );
        assert_eq!(
            Document::of(b"/XL/Worksheets/Sheet1.xml"),
            Some(Document::Sheet)
        );
        assert_eq!(Document::of(b"config.xml"), None);
        assert_eq!(Document::of(b"word/theme.bin"), None);
    }
}
