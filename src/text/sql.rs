//! The statements of a dump that have rows: `INSERT` and `COPY`. The names of
//! the columns come from the statement or from `CREATE TABLE`.

use std::collections::HashMap;
use std::io::{self, Read};
use std::sync::Arc;

use super::{Column, Reader, strange};
use crate::window::{LONGEST_LINE, cut};

/// The longest start of a statement, or definition of a table, that is read.
const LONGEST_HEAD: usize = 1 << 20;
const MOST_TABLES: usize = 100_000;
const MOST_COLUMNS: usize = 4096;

/// What is known of a dump.
#[derive(Debug, Default)]
pub(super) struct Dump {
    /// The columns of each table.
    tables: HashMap<Arc<str>, Vec<String>>,
    /// Whether a backslash in a string takes the meaning of what follows away.
    escapes: bool,
}

impl Dump {
    /// Looks for the line in which a program says that it wrote the dump.
    pub(super) fn notice(&mut self, line: &[u8]) {
        let is_from = |name: &[u8]| line.windows(name.len()).any(|part| part == name);
        if line.starts_with(b"--") && line.len() < 200 {
            self.escapes |=
                is_from(b"MySQL dump") || is_from(b"MariaDB dump") || is_from(b"phpMyAdmin");
        }
    }

    /// The table of a statement and its columns, which the statement names or
    /// else the definition of the table.
    fn columns(&self, head: Head) -> (Option<Arc<str>>, Vec<Column>) {
        let table: Option<Arc<str>> = head.table.map(Arc::from);
        let known = table.as_ref().and_then(|table| self.tables.get(table));
        let names = match known {
            Some(known) if head.columns.is_empty() => known,
            _ => &head.columns,
        };
        let column = |(at, name): (usize, &String)| Column::new(table.as_ref(), Some(name), at);
        (
            table.clone(),
            names.iter().enumerate().map(column).collect(),
        )
    }
}

/// The parts that a statement is read in.
#[derive(Debug, PartialEq, Eq)]
enum Token {
    Word(String),
    /// A name in quotes.
    Name(String),
    Sign(u8),
}

impl Token {
    fn is(&self, word: &str) -> bool {
        matches!(self, Self::Word(found) if found.eq_ignore_ascii_case(word))
    }
}

/// What a statement says before its rows.
#[derive(Debug, Default, PartialEq, Eq)]
struct Head {
    table: Option<String>,
    columns: Vec<String>,
    /// How many bytes it takes.
    length: usize,
    has_backticks: bool,
}

impl<R: Read> Reader<'_, R> {
    /// Reads the statement that starts on this line when it has rows, and returns
    /// whether it did. Otherwise nothing is taken.
    pub(super) fn statement(&mut self, start: &[u8], dump: &mut Dump) -> io::Result<bool> {
        if start.starts_with(b"INSERT ") || start.starts_with(b"REPLACE ") {
            if let Some(head) = self.look(insert_head)? {
                self.insert(head, dump)?;
                return Ok(true);
            }
        } else if start.starts_with(b"COPY ") {
            if let Some(head) = self.look(copy_head)? {
                self.copy(head, dump)?;
                return Ok(true);
            }
        } else if (start.starts_with(b"CREATE TABLE") || start.starts_with(b"CREATE UNLOGGED"))
            && let Some(head) = self.look(definition)?
            && let Some(table) = head.table
            && dump.tables.len() < MOST_TABLES
        {
            // The definition is read again as lines, because it can have comments.
            dump.tables.insert(Arc::from(table), head.columns);
        }
        Ok(false)
    }

    /// Reads ahead until there is enough to understand the start of a statement.
    fn look(&mut self, understand: fn(&[u8]) -> Option<Head>) -> io::Result<Option<Head>> {
        let mut length = 16 << 10;
        loop {
            let text = self.window.peek(length)?;
            let is_whole = text.len() < length;
            let head = understand(text);
            if head.is_some() || is_whole || length >= LONGEST_HEAD {
                return Ok(head);
            }
            length *= 4;
        }
    }

    /// Takes one byte and counts the lines.
    fn take(&mut self) -> io::Result<Option<u8>> {
        let byte = self.window.next()?;
        if let Some(byte) = byte {
            self.window.skip(1);
            if byte == b'\n' {
                self.line += 1;
                self.character = 0;
            }
        }
        Ok(byte)
    }

    fn take_head(&mut self, length: usize) {
        let head = &self.window.ready()[..length];
        self.line += memchr::memchr_iter(b'\n', head).count() as u64;
        self.window.skip(length);
    }

    fn insert(&mut self, head: Head, dump: &mut Dump) -> io::Result<()> {
        self.take_head(head.length);
        dump.escapes |= head.has_backticks;
        let (table, mut columns) = dump.columns(head);
        let mut value = Vec::new();
        loop {
            match self.window.next()? {
                Some(b'(') => {
                    self.take()?;
                    self.tuple(dump.escapes, table.as_ref(), &mut columns, &mut value)?;
                }
                Some(byte) if byte == b',' || byte.is_ascii_whitespace() => {
                    self.take()?;
                }
                _ => return Ok(()),
            }
        }
    }

    /// Reads the values up to the parenthesis that ends the row.
    fn tuple(
        &mut self,
        escapes: bool,
        table: Option<&Arc<str>>,
        columns: &mut Vec<Column>,
        value: &mut Vec<u8>,
    ) -> io::Result<()> {
        let (mut number, mut depth) = (0, 0_u32);
        loop {
            while columns.len() <= number {
                columns.push(Column::new(table, None, columns.len()));
            }
            self.shorten(&columns[number], value);
            let Some(byte) = self.take()? else {
                self.value(&columns[number], value);
                return Ok(());
            };
            match byte {
                b'\'' => {
                    let escapes = escapes || matches!(value.last(), Some(b'E' | b'e'));
                    if value.len() < 16 && value.iter().all(|byte| is_word(*byte) || *byte == b' ')
                    {
                        // A word such as N or _utf8mb4 in front of a string.
                        value.clear();
                    }
                    if self.string(escapes, &columns[number], value)? {
                        self.row += 1;
                        return Ok(());
                    }
                }
                b'(' => {
                    depth += 1;
                    value.push(byte);
                }
                b')' if depth > 0 => {
                    depth -= 1;
                    value.push(byte);
                }
                b',' if depth == 0 => {
                    self.value(&columns[number], value);
                    number = (number + 1).min(MOST_COLUMNS);
                }
                b')' => {
                    self.value(&columns[number], value);
                    self.row += 1;
                    return Ok(());
                }
                _ if byte.is_ascii_whitespace() && value.is_empty() => {}
                _ => {
                    value.push(byte);
                    // The rest of a number or a word at once.
                    let ready = self.window.ready();
                    let is_plain =
                        |byte: &&u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-');
                    let count = ready.iter().take_while(is_plain).count();
                    value.extend_from_slice(&ready[..count]);
                    self.window.skip(count);
                }
            }
        }
    }

    /// Reads a string up to its end. Returns whether the row ends there, which
    /// happens when a quote was read in the wrong way and a new statement starts.
    fn string(&mut self, escapes: bool, column: &Column, value: &mut Vec<u8>) -> io::Result<bool> {
        loop {
            if self.window.ready().is_empty() && !self.window.fill()? {
                return Ok(false);
            }
            let ready = self.window.ready();
            let plain = memchr::memchr3(b'\'', b'\\', b'\n', ready).unwrap_or(ready.len());
            value.extend_from_slice(&ready[..plain]);
            self.window.skip(plain);
            self.shorten(column, value);
            match self.window.next()? {
                Some(b'\'') => {
                    self.take()?;
                    if self.window.next()? != Some(b'\'') {
                        return Ok(false);
                    }
                    self.take()?;
                    value.push(b'\'');
                }
                Some(b'\\') => {
                    self.take()?;
                    if escapes {
                        let byte = self.take()?.unwrap_or(b' ');
                        value.push(unescaped(byte));
                    } else {
                        value.push(b'\\');
                    }
                }
                Some(b'\n') => {
                    self.take()?;
                    value.push(b'\n');
                    let next = self.window.peek(12)?.to_ascii_uppercase();
                    let was_end = value.trim_ascii_end().ends_with(b");");
                    if was_end
                        && (next.starts_with(b"INSERT INTO ")
                            || next.starts_with(b"-- ")
                            || next.starts_with(b"CREATE "))
                    {
                        self.value(column, value);
                        return Ok(true);
                    }
                }
                _ => {}
            }
        }
    }

    /// Looks at a value that is complete.
    fn value(&mut self, column: &Column, value: &mut Vec<u8>) {
        self.strange += strange(value);
        match unhexed(value) {
            Some(bytes) => self.cell(column, &bytes),
            None => self.cell(column, value),
        }
        value.clear();
    }

    /// Looks at the start of a value that gets too long to keep.
    fn shorten(&mut self, column: &Column, value: &mut Vec<u8>) {
        if value.len() > LONGEST_LINE {
            let rest = value.split_off(cut(value));
            self.value(column, value);
            *value = rest;
        }
    }

    /// Reads the rows that `pg_dump` writes: lines with tabs between the values.
    fn copy(&mut self, head: Head, dump: &Dump) -> io::Result<()> {
        self.take_head(head.length);
        let (table, mut columns) = dump.columns(head);
        let (mut number, mut value) = (0, Vec::new());
        while let Some(piece) = self.window.piece()? {
            let text = self.window.text(&piece);
            if number == 0 && value.is_empty() && text == b"\\." {
                self.window.finish(&piece);
                self.line += 1;
                return Ok(());
            }
            let text = text.to_vec();
            self.window.finish(&piece);
            for (at, part) in text.split(|byte| *byte == b'\t').enumerate() {
                if at > 0 {
                    self.value(&columns[number], &mut value);
                    number = (number + 1).min(MOST_COLUMNS);
                }
                while columns.len() <= number {
                    columns.push(Column::new(table.as_ref(), None, columns.len()));
                }
                unescape(part, &mut value);
                self.shorten(&columns[number], &mut value);
            }
            if piece.is_last {
                self.value(&columns[number], &mut value);
                number = 0;
                self.line += 1;
                self.row += 1;
            }
        }
        Ok(())
    }
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80
}

/// Everything up to the rows of `INSERT INTO table (names) VALUES`.
fn insert_head(text: &[u8]) -> Option<Head> {
    const WORDS: [&str; 8] = [
        "INSERT",
        "REPLACE",
        "INTO",
        "IGNORE",
        "DELAYED",
        "LOW_PRIORITY",
        "HIGH_PRIORITY",
        "OR",
    ];
    let mut signs = Signs { text, at: 0 };
    let mut token = signs.next()?;
    while WORDS.iter().any(|word| token.is(word)) {
        token = signs.next()?;
    }
    let mut head = Head::default();
    let mut token = signs.table(token, &mut head)?;
    if token == Token::Sign(b'(') {
        head.columns = signs.names()?;
        token = signs.next()?;
    }
    while ["OVERRIDING", "SYSTEM", "USER", "VALUE"]
        .iter()
        .any(|word| token.is(word))
    {
        token = signs.next()?;
    }
    // Something has to follow, or the word could go on.
    let is_whole = token.is("VALUES") && signs.at < text.len();
    head.length = signs.at;
    head.has_backticks = text[..signs.at].contains(&b'`');
    is_whole.then_some(head)
}

/// Everything up to the rows of `COPY table (names) FROM stdin;`.
fn copy_head(text: &[u8]) -> Option<Head> {
    let mut signs = Signs { text, at: 0 };
    let mut head = Head::default();
    let mut token = signs.next()?;
    if !token.is("COPY") {
        return None;
    }
    token = signs.next()?;
    token = signs.table(token, &mut head)?;
    if token == Token::Sign(b'(') {
        head.columns = signs.names()?;
        token = signs.next()?;
    }
    if !token.is("FROM") || !signs.next()?.is("STDIN") {
        return None;
    }
    let rest = &text[signs.at..];
    let end = memchr::memchr(b'\n', rest)?;
    head.length = signs.at + end + 1;
    rest[..end].contains(&b';').then_some(head)
}

/// The table and its columns from `CREATE TABLE`, when all of it is there.
fn definition(text: &[u8]) -> Option<Head> {
    const NO_COLUMN: [&str; 12] = [
        "PRIMARY",
        "KEY",
        "UNIQUE",
        "CONSTRAINT",
        "INDEX",
        "FULLTEXT",
        "SPATIAL",
        "FOREIGN",
        "CHECK",
        "EXCLUDE",
        "LIKE",
        "PERIOD",
    ];
    let mut signs = Signs { text, at: 0 };
    let mut head = Head::default();
    loop {
        match signs.next()? {
            Token::Sign(b'(') => break,
            Token::Sign(b';') => return None,
            Token::Word(word) | Token::Name(word) => head.table = Some(word),
            Token::Sign(_) => {}
        }
    }
    let (mut depth, mut is_first) = (1, true);
    while depth > 0 {
        let token = signs.next()?;
        let was_first = std::mem::replace(&mut is_first, token == Token::Sign(b',') && depth == 1);
        match token {
            Token::Sign(b'(') => depth += 1,
            Token::Sign(b')') => depth -= 1,
            Token::Name(column) if was_first => head.columns.push(column),
            Token::Word(column)
                if was_first && !NO_COLUMN.contains(&column.to_ascii_uppercase().as_str()) =>
            {
                head.columns.push(column);
            }
            _ => {}
        }
    }
    head.columns.truncate(MOST_COLUMNS);
    Some(head)
}

/// Reads tokens from a text in memory, with strings and comments left out.
struct Signs<'text> {
    text: &'text [u8],
    at: usize,
}

impl Signs<'_> {
    /// Reads a name such as `public.users`, of which the last part counts, and
    /// returns what follows it.
    fn table(&mut self, first: Token, head: &mut Head) -> Option<Token> {
        let mut part = first;
        loop {
            match part {
                Token::Word(name) | Token::Name(name) => head.table = Some(name),
                Token::Sign(_) => return None,
            }
            match self.next()? {
                Token::Sign(b'.') => part = self.next()?,
                other => return Some(other),
            }
        }
    }

    /// The names up to the parenthesis that closes.
    fn names(&mut self) -> Option<Vec<String>> {
        let mut names = Vec::new();
        loop {
            match self.next()? {
                Token::Sign(b')') => return Some(names),
                Token::Word(name) | Token::Name(name) if names.len() < MOST_COLUMNS => {
                    names.push(name);
                }
                Token::Sign(b',') => {}
                _ => return None,
            }
        }
    }

    /// The next token, or nothing when the text ends before it does.
    fn next(&mut self) -> Option<Token> {
        loop {
            let rest = self.text.get(self.at..)?;
            let byte = *rest.first()?;
            let until =
                |ends: &[u8]| memchr::memmem::find(rest, ends).map(|length| length + ends.len());
            if byte.is_ascii_whitespace() {
                self.at += 1;
            } else if rest.starts_with(b"--") {
                self.at += until(b"\n")?;
            } else if rest.starts_with(b"/*") {
                self.at += until(b"*/")?;
            } else if byte == b'\'' {
                self.at += 1 + rest[1..].iter().position(|byte| *byte == b'\'')? + 1;
            } else if let Some(close) = closing(byte) {
                let length = rest[1..].iter().position(|byte| *byte == close)?;
                self.at += length + 2;
                let name = String::from_utf8_lossy(&rest[1..=length]).into_owned();
                return Some(Token::Name(name));
            } else if is_word(byte) {
                let length = rest.iter().position(|byte| !is_word(*byte))?;
                self.at += length;
                let word = String::from_utf8_lossy(&rest[..length]).into_owned();
                return Some(Token::Word(word));
            } else {
                self.at += 1;
                return Some(Token::Sign(byte));
            }
        }
    }
}

fn closing(open: u8) -> Option<u8> {
    match open {
        b'`' | b'"' => Some(open),
        b'[' => Some(b']'),
        _ => None,
    }
}

fn unescaped(byte: u8) -> u8 {
    match byte {
        b'n' => b'\n',
        b'r' => b'\r',
        b't' => b'\t',
        b'0' => 0,
        b'Z' => 26,
        _ => byte,
    }
}

/// Adds a value of `COPY` without its escapes.
fn unescape(part: &[u8], value: &mut Vec<u8>) {
    let mut rest = part.iter();
    while let Some(byte) = rest.next() {
        match byte {
            b'\\' => value.extend(rest.next().map(|byte| unescaped(*byte))),
            _ => value.push(*byte),
        }
    }
}

/// The bytes of a value that is written in hexadecimal, as `0x6162` or `\x6162`.
fn unhexed(value: &[u8]) -> Option<Vec<u8>> {
    let digits = value
        .strip_prefix(b"0x")
        .or_else(|| value.strip_prefix(b"\\x"))?;
    if digits.len() < 14 || digits.len() % 2 != 0 {
        return None;
    }
    let digit = |byte: u8| {
        char::from(byte)
            .to_digit(16)
            .and_then(|digit| u8::try_from(digit).ok())
    };
    digits
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| Some(digit(pair[0])? << 4 | digit(pair[1])?))
        .collect()
}
