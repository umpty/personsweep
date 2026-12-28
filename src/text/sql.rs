//! The statements of a dump that have rows: `INSERT` and `COPY`. The names of
//! the columns come from the statement or from `CREATE TABLE`.

use std::collections::HashMap;
use std::io::{self, Read};
use std::sync::Arc;

use super::characters::decoded;
use super::{Column, Reader, is_text};
use crate::open;
use crate::window::{LONGEST_LINE, cut};

/// The longest start of a statement that is read.
const LONGEST_HEAD: usize = 1 << 20;
const LONGEST_NAME: usize = 256;
const LONGEST_COMMENT: usize = 4 << 10;
const MOST_COMMENTS: usize = 64;
const MOST_TABLES: usize = 100_000;
const MOST_COLUMNS: usize = 4096;
/// A shorter value in hexadecimal is a number, and not a file.
const SMALLEST_FILE: usize = 512;

/// What is known of a dump.
#[derive(Default)]
pub(super) struct Dump {
    /// The columns of each table.
    tables: HashMap<Arc<str>, Vec<String>>,
    /// Whether a backslash in a string takes the meaning of what follows away,
    /// where the dump says so.
    escapes: Option<bool>,
    /// The table that the lines are defining.
    definition: Option<Definition>,
}

impl Dump {
    /// Looks for what tells which program wrote the dump, and reads the names of
    /// the columns of a table.
    pub(super) fn notice(&mut self, line: &[u8], starts_table: bool, is_last: bool) {
        self.escapes = self.escapes.or_else(|| escapes(line));
        if starts_table {
            self.definition = Some(Definition::default());
        }
        let Some(definition) = &mut self.definition else {
            return;
        };
        let mut is_done = line.iter().any(|byte| definition.take(*byte));
        is_done |= is_last && definition.take(b'\n');
        if is_done
            && let Some(definition) = self.definition.take()
            && let Some(table) = definition.table
            && self.tables.len() < MOST_TABLES
        {
            self.tables.insert(Arc::from(table), definition.columns);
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

/// Whether a line of the start has a statement that a dump has. Rows with tabs
/// between the values stand there as a table, and must be read as the dump says.
pub(super) fn has_statements(sample: &[u8]) -> bool {
    const STARTS: [&[u8]; 3] = [b"INSERT INTO ", b"REPLACE INTO ", b"CREATE TABLE "];
    sample.split(|byte| *byte == b'\n').any(|line| {
        let line = line.trim_ascii_start();
        let starts = |word: &[u8]| {
            line.get(..word.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(word))
        };
        STARTS.iter().any(|word| starts(word))
            || starts(b"COPY ")
                && line
                    .windows(b"FROM stdin".len())
                    .any(|part| part.eq_ignore_ascii_case(b"FROM stdin"))
    })
}

/// What a line outside of a string says about the backslash.
fn escapes(line: &[u8]) -> Option<bool> {
    let has = |name: &[u8]| memchr::memmem::find(line, name).is_some();
    let of_mysql: &[&[u8]] = &[b"MySQL dump", b"MariaDB dump", b"phpMyAdmin"];
    let of_postgres: &[&[u8]] = &[b"PostgreSQL database"];
    if line.len() > 400 {
        return None;
    }
    if line.starts_with(b"--") {
        if of_mysql.iter().any(|name| has(name)) {
            return Some(true);
        }
        return of_postgres.iter().any(|name| has(name)).then_some(false);
    }
    if line.starts_with(b"/*!")
        || line.starts_with(b"LOCK TABLES")
        || line.starts_with(b")") && has(b"ENGINE=")
    {
        return Some(true);
    }
    let is_other =
        line.starts_with(b"PRAGMA ") || line.starts_with(b"SET standard_conforming_strings = on");
    is_other.then_some(false)
}

/// Whether what follows a quote behind a backslash shows that the string ended
/// there: another value, or the end of the row.
fn ends_string(next: &[u8]) -> bool {
    let next = next.trim_ascii_start();
    let Some((sign, rest)) = next.split_first() else {
        return true;
    };
    let rest = rest.trim_ascii_start();
    let starts =
        |word: &&[u8]| rest.len() >= word.len() && rest[..word.len()].eq_ignore_ascii_case(word);
    match sign {
        b')' => rest
            .first()
            .is_none_or(|byte| matches!(byte, b',' | b';' | b')') || rest.len() < next.len() - 1),
        b',' => {
            let words: &[&[u8]] = &[
                b"NULL", b"TRUE", b"FALSE", b"DEFAULT", b"N'", b"E'", b"X'", b"_",
            ];
            rest.first()
                .is_none_or(|byte| byte.is_ascii_digit() || matches!(byte, b'\'' | b'-' | b'('))
                || words.iter().any(starts)
        }
        _ => false,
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
#[derive(Default)]
struct Head {
    table: Option<String>,
    columns: Vec<String>,
    /// How many bytes it takes.
    length: usize,
    has_backticks: bool,
    /// The sign between the values when the rows are in the form of CSV.
    csv: Option<u8>,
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
        } else if start.starts_with(b"COPY ")
            && let Some(head) = self.look(copy_head)?
        {
            self.copy(head, dump)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Reads ahead until there is enough to understand the start of a statement.
    fn look(&mut self, understand: fn(&[u8]) -> Result<Head, Not>) -> io::Result<Option<Head>> {
        let mut length = 4 << 10;
        loop {
            let text = self.window.peek(length)?;
            let is_whole = text.len() < length;
            match understand(text) {
                Err(Not::Yet) if !is_whole && length < LONGEST_HEAD => {}
                head => return Ok(head.ok()),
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
        if head.has_backticks {
            dump.escapes = Some(true);
        }
        let (table, mut columns) = dump.columns(head);
        let mut value = Vec::new();
        loop {
            match self.window.next()? {
                Some(b'(') => {
                    self.take()?;
                    self.tuple(&mut dump.escapes, table.as_ref(), &mut columns, &mut value)?;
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
        escapes: &mut Option<bool>,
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
                    // A string of PostgreSQL that has them whatever the dump says.
                    let mut always = Some(true);
                    let has_escapes = matches!(value[..], [b'E' | b'e']);
                    let escapes = if has_escapes {
                        &mut always
                    } else {
                        &mut *escapes
                    };
                    if matches!(value[..], [b'X' | b'x']) {
                        *value = b"\\x".to_vec();
                    } else if value.len() < 16
                        && value.iter().all(|byte| is_word(*byte) || *byte == b' ')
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
    fn string(
        &mut self,
        escapes: &mut Option<bool>,
        column: &Column,
        value: &mut Vec<u8>,
    ) -> io::Result<bool> {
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
                    let next = self.window.peek(64)?;
                    let is_escape = escapes.unwrap_or_else(|| match next {
                        [b'\\', ..] => true,
                        [b'\'', rest @ ..] => !ends_string(rest),
                        _ => false,
                    });
                    if is_escape {
                        let byte = self.take()?.unwrap_or(b' ');
                        if byte == b'\'' {
                            *escapes = Some(true);
                        }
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
        if let Some(bytes) = unhexed(value) {
            if bytes.len() >= SMALLEST_FILE && !is_text(&bytes) && !open::is_media(&bytes) {
                self.foreign += bytes.len() as u64;
            }
            self.cell(column, column.label, &bytes);
        } else {
            self.cell(column, column.label, value);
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

    /// Reads the rows of `COPY ... WITH (FORMAT csv)`.
    fn copy_csv(&mut self, head: Head, dump: &Dump, delimiter: u8) -> io::Result<()> {
        let (table, mut columns) = dump.columns(head);
        let (mut number, mut value, mut is_quoted) = (0, Vec::new(), false);
        while let Some(piece) = self.window.piece()? {
            let text = self.window.text(&piece).to_vec();
            self.window.finish(&piece);
            if number == 0 && value.is_empty() && !is_quoted && text == b"\\." {
                self.line += 1;
                return Ok(());
            }
            let mut at = 0;
            while at < text.len() {
                let byte = text[at];
                at += 1;
                if is_quoted {
                    if byte != b'"' {
                        value.push(byte);
                    } else if text.get(at) == Some(&b'"') {
                        value.push(b'"');
                        at += 1;
                    } else {
                        is_quoted = false;
                    }
                } else if byte == b'"' && value.is_empty() {
                    is_quoted = true;
                } else if byte == delimiter {
                    while columns.len() <= number {
                        columns.push(Column::new(table.as_ref(), None, columns.len()));
                    }
                    self.value(&columns[number], &mut value);
                    number = (number + 1).min(MOST_COLUMNS);
                } else {
                    value.push(byte);
                }
            }
            while columns.len() <= number {
                columns.push(Column::new(table.as_ref(), None, columns.len()));
            }
            self.shorten(&columns[number], &mut value);
            if piece.is_last {
                self.line += 1;
                if is_quoted {
                    value.push(b'\n');
                } else {
                    self.value(&columns[number], &mut value);
                    number = 0;
                    self.row += 1;
                }
            }
        }
        Ok(())
    }

    /// Reads the rows that `pg_dump` writes: lines with tabs between the values.
    fn copy(&mut self, head: Head, dump: &Dump) -> io::Result<()> {
        self.take_head(head.length);
        if let Some(delimiter) = head.csv {
            return self.copy_csv(head, dump, delimiter);
        }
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

/// The sign between the values when what follows `FROM stdin` says CSV.
fn csv_form(options: &[u8]) -> Option<u8> {
    let lower = options.to_ascii_lowercase();
    memchr::memmem::find(&lower, b"csv")?;
    let delimiter = memchr::memmem::find(&lower, b"delimiter").and_then(|at| {
        let rest = &options[at + 9..];
        let quote = rest.iter().position(|byte| *byte == b'\'')?;
        rest.get(quote + 1).copied()
    });
    Some(delimiter.unwrap_or(b','))
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80
}

/// Why a text is not the start of a statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Not {
    /// It is not one.
    Ever,
    /// It ends too early to know.
    Yet,
}

/// Everything up to the rows of `INSERT INTO table (names) VALUES`.
fn insert_head(text: &[u8]) -> Result<Head, Not> {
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
    let mut signs = Signs::new(text);
    let mut token = signs.next()?;
    let mut words = 0;
    while WORDS.iter().any(|word| token.is(word)) {
        words += 1;
        if words > 5 {
            return Err(Not::Ever);
        }
        token = signs.next()?;
    }
    let mut head = Head::default();
    let mut token = signs.table(token, &mut head)?;
    if token == Token::Sign(b'(') {
        head.columns = signs.names()?;
        token = signs.next()?;
    }
    if token.is("OVERRIDING") {
        signs.next()?;
        signs.next()?;
        token = signs.next()?;
    }
    if !token.is("VALUES") {
        return Err(Not::Ever);
    }
    head.length = signs.at;
    head.has_backticks = text[..signs.at].contains(&b'`');
    Ok(head)
}

/// Everything up to the rows of `COPY table (names) FROM stdin;`.
fn copy_head(text: &[u8]) -> Result<Head, Not> {
    let mut signs = Signs::new(text);
    let mut head = Head::default();
    if !signs.next()?.is("COPY") {
        return Err(Not::Ever);
    }
    let token = signs.next()?;
    let mut token = signs.table(token, &mut head)?;
    if token == Token::Sign(b'(') {
        head.columns = signs.names()?;
        token = signs.next()?;
    }
    if !token.is("FROM") || !signs.next()?.is("STDIN") {
        return Err(Not::Ever);
    }
    let rest = &text[signs.at..];
    let end = memchr::memchr(b'\n', rest);
    if end.unwrap_or(rest.len()) > LONGEST_NAME {
        return Err(Not::Ever);
    }
    let end = end.ok_or(Not::Yet)?;
    head.length = signs.at + end + 1;
    if rest[..end].contains(&b';') {
        head.csv = csv_form(&rest[..end]);
        Ok(head)
    } else {
        Err(Not::Ever)
    }
}

/// Reads tokens from a text in memory, with comments left out.
struct Signs<'text> {
    text: &'text [u8],
    at: usize,
    comments: usize,
}

impl<'text> Signs<'text> {
    fn new(text: &'text [u8]) -> Self {
        Self {
            text,
            at: 0,
            comments: 0,
        }
    }

    /// Reads a name such as `public.users`, of which the last part counts, and
    /// returns what follows it.
    fn table(&mut self, first: Token, head: &mut Head) -> Result<Token, Not> {
        let mut part = first;
        for _ in 0..5 {
            match part {
                Token::Word(name) | Token::Name(name) => head.table = Some(name),
                Token::Sign(_) => return Err(Not::Ever),
            }
            match self.next()? {
                Token::Sign(b'.') => part = self.next()?,
                other => return Ok(other),
            }
        }
        Err(Not::Ever)
    }

    /// The names up to the parenthesis that closes.
    fn names(&mut self) -> Result<Vec<String>, Not> {
        let mut names = Vec::new();
        loop {
            match self.next()? {
                Token::Word(name) | Token::Name(name) if names.len() < MOST_COLUMNS => {
                    names.push(name);
                }
                _ => return Err(Not::Ever),
            }
            match self.next()? {
                Token::Sign(b')') => return Ok(names),
                Token::Sign(b',') => {}
                _ => return Err(Not::Ever),
            }
        }
    }

    /// Where something ends that can only be so long.
    fn end(&self, from: usize, end: &[u8], longest: usize) -> Result<usize, Not> {
        let rest = &self.text[from..];
        let near = &rest[..rest.len().min(longest + end.len())];
        match memchr::memmem::find(near, end) {
            Some(length) => Ok(from + length),
            None if near.len() < rest.len() => Err(Not::Ever),
            None => Err(Not::Yet),
        }
    }

    /// The next token. The text has to go on behind it, or it could be longer.
    fn next(&mut self) -> Result<Token, Not> {
        loop {
            let rest = &self.text[self.at..];
            let space = rest
                .iter()
                .take_while(|byte| byte.is_ascii_whitespace())
                .count();
            if space > LONGEST_COMMENT {
                return Err(Not::Ever);
            }
            self.at += space;
            let rest = &rest[space..];
            let Some(byte) = rest.first().copied() else {
                return Err(Not::Yet);
            };
            let is_line = rest.starts_with(b"--");
            if is_line || rest.starts_with(b"/*") {
                self.comments += 1;
                if self.comments > MOST_COMMENTS {
                    return Err(Not::Ever);
                }
                let end: &[u8] = if is_line { b"\n" } else { b"*/" };
                self.at = self.end(self.at + 2, end, LONGEST_COMMENT)? + end.len();
            } else if let Some(close) = closing(byte) {
                let start = self.at + 1;
                let end = self.end(start, &[close], LONGEST_NAME)?;
                self.at = end + 1;
                return Ok(Token::Name(decoded(&self.text[start..end])));
            } else if is_word(byte) {
                let length = rest
                    .iter()
                    .take(LONGEST_NAME + 1)
                    .take_while(|byte| is_word(**byte))
                    .count();
                if length > LONGEST_NAME {
                    return Err(Not::Ever);
                }
                if length == rest.len() {
                    return Err(Not::Yet);
                }
                self.at += length;
                return Ok(Token::Word(decoded(&rest[..length])));
            } else {
                self.at += 1;
                return Ok(Token::Sign(byte));
            }
        }
    }
}

/// Reads the names of the columns from `CREATE TABLE`, one byte at a time.
#[derive(Default)]
struct Definition {
    table: Option<String>,
    columns: Vec<String>,
    inside: Inside,
    held: Vec<u8>,
    depth: u32,
    /// Whether a comma was just before, so that a name can follow.
    is_first: bool,
}

/// What a byte of a definition is a part of.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Inside {
    #[default]
    Nothing,
    Word,
    /// Up to this sign.
    Name(u8),
    String,
    Line,
    Comment,
}

impl Definition {
    /// Takes the next byte, and returns whether the definition ends there.
    fn take(&mut self, byte: u8) -> bool {
        match self.inside {
            Inside::String => {
                if byte == b'\'' {
                    self.inside = Inside::Nothing;
                }
            }
            Inside::Line => {
                if byte == b'\n' {
                    self.inside = Inside::Nothing;
                }
            }
            Inside::Comment => {
                if byte == b'/' && self.held == b"*" {
                    self.inside = Inside::Nothing;
                }
                self.held.clear();
                self.held.push(byte);
                if self.inside == Inside::Nothing {
                    self.held.clear();
                }
            }
            Inside::Name(close) => {
                if byte == close {
                    self.inside = Inside::Nothing;
                    self.name(false);
                } else if self.held.len() < LONGEST_NAME {
                    self.held.push(byte);
                }
            }
            Inside::Word if is_word(byte) => {
                if self.held.len() < LONGEST_NAME {
                    self.held.push(byte);
                }
            }
            Inside::Word => {
                self.inside = Inside::Nothing;
                self.name(true);
                return self.sign(byte);
            }
            Inside::Nothing => return self.sign(byte),
        }
        false
    }

    /// A name or a word that is complete.
    fn name(&mut self, is_word: bool) {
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
        let name = decoded(&std::mem::take(&mut self.held));
        if self.depth == 0 {
            self.table = Some(name);
        } else if std::mem::take(&mut self.is_first)
            && self.columns.len() < MOST_COLUMNS
            && !(is_word && NO_COLUMN.contains(&name.to_ascii_uppercase().as_str()))
        {
            self.columns.push(name);
        }
    }

    fn sign(&mut self, byte: u8) -> bool {
        let before = std::mem::take(&mut self.held);
        match byte {
            b'\'' => self.inside = Inside::String,
            b'-' if before == b"-" => self.inside = Inside::Line,
            b'*' if before == b"/" => self.inside = Inside::Comment,
            b'-' | b'/' => self.held.push(byte),
            b'(' => {
                self.depth += 1;
                self.is_first = self.depth == 1;
            }
            b')' => {
                self.depth = self.depth.saturating_sub(1);
                return self.depth == 0;
            }
            b',' => self.is_first = self.depth == 1,
            b';' if self.depth == 0 => {
                self.table = None;
                return true;
            }
            _ if closing(byte).is_some() => {
                self.inside = Inside::Name(closing(byte).unwrap_or(byte));
            }
            _ if is_word(byte) => {
                self.inside = Inside::Word;
                self.held.push(byte);
            }
            _ => {}
        }
        false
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
