//! Makes one text in UTF-8 of what a file has, and keeps the account: every byte
//! is either text that is read or counted as something else.

use std::io::{self, Read};

/// How much is judged at once.
const CHUNK: usize = 1 << 10;
const BLOCK: usize = 64 * CHUNK;
/// Longer rows of zeros are empty space, as in a file that was made larger.
const LONG_ZEROS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Order {
    Little,
    Big,
}

/// What a part of a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Plain,
    /// Two bytes for each character.
    Wide(Order),
    /// Text in which some characters take two bytes, or with zeros in it.
    Mixed,
    Foreign,
}

/// Whether the start of a file is text of any kind.
pub(crate) fn is_text(sample: &[u8]) -> bool {
    let marked = mark(sample).is_some() || mark_four(sample).is_some();
    let mut chunks = sample.chunks(CHUNK);
    marked
        || chunks
            .next()
            .is_none_or(|first| judge(first) != Part::Foreign)
}

/// A short text whose encoding is not known: in UTF-8, or else in the older one of
/// Western Europe.
pub(crate) fn decoded(text: &[u8]) -> String {
    match str::from_utf8(text) {
        Ok(text) => text.to_owned(),
        Err(_) => text.iter().map(|byte| char::from(*byte)).collect(),
    }
}

fn mark(sample: &[u8]) -> Option<Order> {
    match sample {
        [0xff, 0xfe, 0, 0, ..] => None,
        [0xff, 0xfe, ..] => Some(Order::Little),
        [0xfe, 0xff, ..] => Some(Order::Big),
        _ => None,
    }
}

/// The mark of text with four bytes for each character, as Windows PowerShell
/// writes with `-Encoding UTF32`.
fn mark_four(sample: &[u8]) -> Option<Order> {
    match sample {
        [0xff, 0xfe, 0, 0, ..] => Some(Order::Little),
        [0, 0, 0xfe, 0xff, ..] => Some(Order::Big),
        _ => None,
    }
}

fn is_plain(byte: u8) -> bool {
    matches!(byte, b' '..=b'~' | b'\t' | b'\n' | b'\r')
}

fn judge(chunk: &[u8]) -> Part {
    // Nearly all chunks end here, and a processor looks at many bytes at once.
    if chunk.iter().fold(true, |all, byte| all & is_plain(*byte)) {
        return Part::Plain;
    }
    let zeros = memchr::memchr_iter(0, chunk).count();
    if zeros * 5 > chunk.len()
        && let Some(order) = by_zeros(chunk)
    {
        return Part::Wide(order);
    }
    if zeros == 0 {
        return if is_readable(chunk) {
            Part::Plain
        } else {
            Part::Foreign
        };
    }
    let kept = without_zeros(chunk);
    let short = chunk
        .chunk_by(|one, other| (*one == 0) == (*other == 0))
        .filter(|run| run[0] == 0 && run.len() < LONG_ZEROS)
        .map(<[u8]>::len)
        .sum::<usize>();
    let dropped = chunk.len() - kept.len();
    let left = short.saturating_sub(dropped);
    if is_readable(&kept) && left * 3 <= chunk.len() - zeros {
        Part::Mixed
    } else {
        Part::Foreign
    }
}

/// Whether the bytes are letters of some encoding, and signs that text has.
fn is_readable(chunk: &[u8]) -> bool {
    // Those that some formats of messages put between their fields are left out,
    // the backspace of old manual pages and what ends a file of DOS.
    let odd = |byte: &&u8| matches!(byte, 5 | 6 | 14..=25 | 127);
    let odd = chunk.iter().filter(odd).count();
    if odd * 256 >= chunk.len() && odd > 0 {
        return false;
    }
    let foreign: usize = chunk.utf8_chunks().map(|part| part.invalid().len()).sum();
    // A letter can be cut at both ends of the chunk.
    if foreign <= 6 || foreign * 10 <= chunk.len() {
        return true;
    }
    // Greek and Russian in an old encoding still have the spaces of all texts,
    // which the encoding of large IBM machines and packed data do not.
    let spaces = chunk
        .iter()
        .filter(|byte| matches!(byte, b' ' | b'\n' | b',' | b';' | b'\t'));
    spaces.count() * 25 >= chunk.len()
}

/// Whether other text stands between that in two bytes for each character. By
/// chance a few letters of China look like that, and more than these do not.
fn has_plain_run(chunk: &[u8]) -> bool {
    const LONG: usize = 12;
    let runs = chunk.chunk_by(|one, other| is_plain(*one) == is_plain(*other));
    runs.into_iter()
        .any(|run| is_plain(run[0]) && run.len() >= LONG)
}

/// Tells two bytes for each character from the zeros in every second place.
fn by_zeros(chunk: &[u8]) -> Option<Order> {
    let pairs = chunk.len() / 2;
    if pairs < 4 || has_plain_run(chunk) {
        return None;
    }
    let half = |odd: usize| chunk[..pairs * 2].iter().skip(odd).step_by(2);
    let zeros = |odd: usize| half(odd).filter(|byte| **byte == 0).count();
    // One pair the other way round, and the text does not start with the chunk.
    let is_turned = |odd: usize| {
        let turned = |pair: &&[u8; 2]| is_plain(pair[1 - odd]) && pair[odd] == 0;
        chunk.as_chunks::<2>().0.iter().any(|pair| turned(&pair))
    };
    let is_text = |odd: usize| {
        half(odd)
            .filter(|byte| matches!(byte, 0..=8 | 14..=31))
            .count()
            * 20
            <= pairs
    };
    if zeros(1) * 10 > pairs * 9 && is_text(0) && !is_turned(0) {
        Some(Order::Little)
    } else if zeros(0) * 10 > pairs * 9 && is_text(1) && !is_turned(1) {
        Some(Order::Big)
    } else {
        None
    }
}

/// Leaves out the zeros that stand in every second place, so that a text in two
/// bytes for each character can be read wherever it starts.
fn without_zeros(chunk: &[u8]) -> Vec<u8> {
    let is_wide = |at: usize| {
        let near = |other: Option<usize>| other.and_then(|other| chunk.get(other)).copied();
        let sides = [near(at.checked_sub(1)), near(Some(at + 1))];
        let next = [near(at.checked_sub(2)), near(Some(at + 2))];
        sides.iter().flatten().all(|side| *side != 0) && next.contains(&Some(0))
    };
    let kept = (0..chunk.len()).filter(|at| chunk[*at] != 0 || !is_wide(*at));
    kept.map(|at| chunk[at]).collect()
}

/// Reads any file as text in UTF-8.
pub(crate) struct Characters<R> {
    inner: R,
    /// What the mark at the start says.
    order: Option<Order>,
    /// Whether the mark at the start says four bytes for each character.
    four: Option<Order>,
    is_started: bool,
    /// Lines end with a return only, as on the first Macs and still in Excel.
    has_old_ends: bool,
    is_done: bool,
    failure: Option<io::Error>,
    rest: Vec<u8>,
    ready: Vec<u8>,
    given: usize,
    passed: u64,
    /// Up to here the format has a list of numbers, which is not text and is known.
    known: u64,
    foreign: u64,
}

impl<R: Read> Characters<R> {
    pub(crate) fn new(inner: R, known: u64) -> Self {
        Self {
            inner,
            order: None,
            four: None,
            is_started: false,
            has_old_ends: false,
            is_done: false,
            failure: None,
            rest: Vec::new(),
            ready: Vec::new(),
            given: 0,
            passed: 0,
            known,
            foreign: 0,
        }
    }

    /// How many bytes were in parts that are not text, or what went wrong. That is
    /// told here and not while reading, so that what came before is used.
    pub(crate) fn finish(self) -> io::Result<u64> {
        match self.failure {
            Some(error) => Err(error),
            None => Ok(self.foreign),
        }
    }

    fn refill(&mut self) {
        self.ready.clear();
        self.given = 0;
        while self.rest.len() < BLOCK && !self.is_done && self.failure.is_none() {
            let start = self.rest.len();
            self.rest.resize(start + BLOCK, 0);
            let read = self.inner.read(&mut self.rest[start..]);
            self.rest
                .truncate(start + read.as_ref().map_or(0, |count| *count));
            match read {
                Ok(count) => self.is_done = count == 0,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => self.failure = Some(error),
            }
        }
        let is_start = !std::mem::replace(&mut self.is_started, true);
        if is_start {
            self.order = mark(&self.rest);
            self.four = mark_four(&self.rest);
        }
        let is_last = self.is_done || self.failure.is_some();
        let whole = if is_last {
            self.rest.len()
        } else {
            // One stays, so that a short end can be judged together with it.
            (self.rest.len() / CHUNK - 1) * CHUNK
        };
        let rows = if is_last && whole % CHUNK < CHUNK / 2 {
            (whole / CHUNK).max(1)
        } else {
            whole.div_ceil(CHUNK)
        };
        let mut rest = std::mem::take(&mut self.rest);
        for row in 0..rows {
            let end = if row + 1 == rows {
                whole
            } else {
                (row + 1) * CHUNK
            };
            let chunk = &rest[row * CHUNK..end];
            self.take(chunk);
            self.passed += chunk.len() as u64;
        }
        if is_start {
            let has = |sign| memchr::memchr(sign, &self.ready).is_some();
            self.has_old_ends = has(b'\r') && !has(b'\n');
        }
        if self.has_old_ends {
            for byte in self.ready.iter_mut().filter(|byte| **byte == b'\r') {
                *byte = b'\n';
            }
        }
        rest.drain(..whole);
        self.rest = rest;
    }

    fn take(&mut self, chunk: &[u8]) {
        if let Some(order) = self.four {
            widen_four(chunk, order, &mut self.ready);
            if self.passed >= self.known {
                self.foreign += (chunk.len() % 4) as u64;
            }
            return;
        }
        let part = match (judge(chunk), self.order) {
            // Letters of other alphabets have no zeros, and then the mark says it.
            (part @ (Part::Plain | Part::Mixed | Part::Foreign), Some(order))
                if !is_all_plain(chunk) && is_wide_text(chunk, order) =>
            {
                match part {
                    _ if !has_plain_run(chunk) => Part::Wide(order),
                    Part::Foreign => Part::Mixed,
                    part => part,
                }
            }
            (part, _) => part,
        };
        match part {
            Part::Plain => self.ready.extend_from_slice(chunk),
            Part::Wide(order) => widen(chunk, order, &mut self.ready),
            Part::Mixed => self.ready.extend(without_zeros(chunk)),
            Part::Foreign => {
                if self.passed >= self.known {
                    self.foreign += chunk.len() as u64;
                }
                self.ready.extend(without_zeros(chunk));
            }
        }
    }
}

fn is_all_plain(chunk: &[u8]) -> bool {
    chunk.iter().all(|byte| is_plain(*byte))
}

fn units(chunk: &[u8], order: Order) -> impl Iterator<Item = u16> {
    chunk
        .as_chunks::<2>()
        .0
        .iter()
        .map(move |pair| match order {
            Order::Little => u16::from_le_bytes(*pair),
            Order::Big => u16::from_be_bytes(*pair),
        })
}

/// Whether these are letters when two bytes make one: most are of a few near
/// alphabets, and nearly none are of no use.
fn is_wide_text(chunk: &[u8], order: Order) -> bool {
    let total = chunk.len() / 2;
    let odd = char::decode_utf16(units(chunk, order))
        .filter(|character| match character {
            Ok(character) => {
                character.is_control() && !matches!(character, '\t' | '\r' | '\n')
                    || matches!(character, '\u{e000}'..='\u{f8ff}')
            }
            Err(_) => true,
        })
        .count();
    odd * 50 <= total.max(50)
}

fn widen(chunk: &[u8], order: Order, into: &mut Vec<u8>) {
    for character in char::decode_utf16(units(chunk, order)) {
        let character = character.unwrap_or(char::REPLACEMENT_CHARACTER);
        into.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
    }
    into.extend_from_slice(chunk.as_chunks::<2>().1);
}

fn widen_four(chunk: &[u8], order: Order, into: &mut Vec<u8>) {
    let (whole, rest) = chunk.as_chunks::<4>();
    for four in whole {
        let number = match order {
            Order::Little => u32::from_le_bytes(*four),
            Order::Big => u32::from_be_bytes(*four),
        };
        let character = char::from_u32(number).unwrap_or(char::REPLACEMENT_CHARACTER);
        into.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
    }
    into.extend_from_slice(rest);
}

impl<R: Read> Read for Characters<R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        while self.given == self.ready.len() {
            if (self.is_done || self.failure.is_some()) && self.rest.is_empty() {
                return Ok(0);
            }
            self.refill();
        }
        let count = into.len().min(self.ready.len() - self.given);
        into[..count].copy_from_slice(&self.ready[self.given..self.given + count]);
        self.given += count;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bytes: &[u8]) -> (String, u64) {
        let mut characters = Characters::new(bytes, 0);
        let mut text = Vec::new();
        characters.read_to_end(&mut text).unwrap();
        (
            String::from_utf8_lossy(&text).into_owned(),
            characters.finish().unwrap(),
        )
    }

    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    fn noise(count: u32) -> Vec<u8> {
        (0..count)
            .map(|at| at.wrapping_mul(2_654_435_761).to_be_bytes()[0])
            .collect()
    }

    #[test]
    fn two_bytes_for_each_character_are_read_with_and_without_a_mark() {
        let text = "Naam;Stra\u{df}e\r\nZo\u{eb};999\r\n".repeat(200);
        for mark in ["", "\u{feff}"] {
            let little = wide(&format!("{mark}{text}"));
            let big: Vec<u8> = little
                .chunks(2)
                .flat_map(|pair| [pair[1], pair[0]])
                .collect();
            for bytes in [little, big] {
                assert_eq!(read(&bytes), (format!("{mark}{text}"), 0));
            }
        }
        let greek =
            "\u{feff}\u{3ba}\u{3b1}\u{3bb}\u{3b7}\u{3bc}\u{3ad}\u{3c1}\u{3b1} 12\r\n".repeat(200);
        assert_eq!(read(&wide(&greek)), (greek, 0));
    }

    #[test]
    fn a_text_can_change_its_encoding_anywhere() {
        for before in [0, 1, 7, 1000, 5001] {
            let mut bytes = b"plain text\n".repeat(before);
            bytes.extend_from_slice(&wide("bsn 999900055\r\n"));
            bytes.extend_from_slice(b"iban of zork\n");
            bytes.extend_from_slice(&wide("bsn 999900018\r\n").repeat(200));
            let (text, foreign) = read(&bytes);
            assert!(
                text.contains("bsn 999900055") && text.contains("iban of zork"),
                "{before}"
            );
            assert_eq!(text.matches("bsn 999900018").count(), 200, "{before}");
            assert_eq!(foreign, 0, "{before}");
        }
        // One byte is enough to turn all pairs that follow around.
        let bytes = [
            wide("bsn 999900055"),
            b"\n".to_vec(),
            wide(&"done ".repeat(400)),
        ]
        .concat();
        assert!(read(&bytes).0.contains("bsn 999900055"));
    }

    #[test]
    fn other_text_behind_a_mark_is_read_too() {
        for lines in [1, 3, 20, 200] {
            for before in [1, 20, 50, 77, 1000] {
                let mut bytes = wide(&format!("\u{feff}{}", "start zo\u{eb}\r\n".repeat(before)));
                bytes.extend(b"bsn=999900055\r\n".repeat(lines));
                let (text, foreign) = read(&bytes);
                assert_eq!(
                    (text.matches("bsn=999900055\r\n").count(), foreign),
                    (lines, 0),
                    "{before}"
                );
            }
        }
    }

    #[test]
    fn what_is_not_text_is_counted_however_much_text_there_is() {
        for text in [0, 100, 200_000] {
            for length in [300, 4096, 100_000] {
                let mut bytes = b"2026-05-01 10:00:00 done\n".repeat(text);
                bytes.extend_from_slice(&noise(length));
                assert!(read(&bytes).1 > 0, "{text} {length}");
            }
        }
        // Whole numbers of four bytes.
        let numbers: Vec<u8> = (0..3000_u32)
            .flat_map(|number| (number % 9).to_le_bytes())
            .collect();
        assert!(read(&numbers).1 > 0);
        // Letters, digits and spaces of the machines of IBM.
        let old: Vec<u8> = [0xd5_u8, 0x81, 0x81, 0x94, 0x40, 0xf9, 0xf9, 0xf0, 0x15].repeat(300);
        assert!(read(&old).1 > 0);
    }

    #[test]
    fn texts_with_signs_of_their_own_are_text() {
        assert_eq!(read(b"999900055\r\n\x1a").1, 0);
        for count in [1, 9, 57, 58, 3641] {
            assert_eq!(
                read(&b"Name of a field\0\n\0".repeat(count)).1,
                0,
                "{count}"
            );
        }
        for text in [
            &b"8=FIX.4.4\x0135=D\x0149=ZORK\x01\n"[..],
            b"\x01{1:F01TESTNL2AXXXX}{4:\r\n:25:NL73\r\n-}\x03",
            b"one\0two two\0three\0",
            b"\x1b[31mred\x1b[0m and N\x08NA\x08AM\x08ME\x08E\n",
            b"caf\xe9 cr\xe8me d\xfbment\n",
            b"\xcf\xf0\xe8\xe2\xe5\xf2 \xe2\xf1\xe5\xec, \xea\xe0\xea \xe4\xe5\xeb\xe0\n",
        ] {
            assert_eq!(read(&text.repeat(100)).1, 0, "{}", text.escape_ascii());
        }
        let mut hole = vec![0; 100_000];
        hole.extend_from_slice(b"after a crash\n");
        assert_eq!(read(&hole).1, 0);
    }
}
