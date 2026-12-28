//! Makes names fit to show. They can hold personal data themselves, and
//! characters that deceive the reader or control a terminal.

use std::fmt::Write as _;

use crate::check::{iban_length, passes};
use crate::detect::{self, Context, Hit, Sink};
use crate::finding::Place;
use crate::kind::{Kind, Kinds};
use crate::open::Name;

/// The places in a text where something was found, sure or not.
struct Spots(Vec<(usize, usize)>);

impl Sink for Spots {
    fn hit(&mut self, hit: Hit) {
        self.0.push((hit.start, hit.end));
    }

    fn counted(&mut self, _: Kinds, _: Kinds, _: &[u8], _: usize) {}
}

/// Every word with an at sign in it, whether it is a mail address or not, up to the
/// next space or sign of a path. Only the version of a package is none, as in
/// `react@18.2.0`.
fn around_signs(text: &[u8]) -> Vec<(usize, usize)> {
    let is_part =
        |byte: &u8| !byte.is_ascii_whitespace() && !b"/\\:;,\"'<>()[]{}|=&?".contains(byte);
    let mut start = 0;
    let mut spots = Vec::new();
    for word in text.chunk_by(|one, other| is_part(one) == is_part(other)) {
        let encoded = memchr::memmem::find(word, b"%40").map(|at| (at, 3));
        let sign = memchr::memchr(b'@', word).map(|at| (at, 1)).or(encoded);
        if let Some((at, width)) = sign {
            let (before, after) = (&word[..at], &word[at + width..]);
            let is_version = after
                .iter()
                .all(|byte| byte.is_ascii_digit() || *byte == b'.');
            // A scope of packages starts with the sign, as in `@types/node`.
            let is_scope = before.is_empty() && !after.contains(&b'@');
            if !is_version && !is_scope {
                spots.push((start, start + word.len()));
            }
        }
        start += word.len();
    }
    spots
}

/// Rows of eight digits or more, also with signs between them, unless they are a
/// day of this century with a time.
fn long_numbers(text: &[u8]) -> Vec<(usize, usize)> {
    let mut spots = Vec::new();
    let mut at = 0;
    while at < text.len() {
        if !text[at].is_ascii_digit() {
            at += 1;
            continue;
        }
        let (start, mut end, mut digits) = (at, at, Vec::new());
        while at < text.len() && at - end <= 3 {
            if text[at].is_ascii_digit() {
                digits.push(text[at]);
                end = at + 1;
            } else if !b" -._+()/".contains(&text[at]) && !matches!(text[at], 0xc2 | 0xa0) {
                break;
            }
            at += 1;
        }
        at = end;
        if digits.len() >= 8 && !is_day_and_time(&digits) {
            spots.push((start, end));
        }
    }
    spots
}

fn is_day_and_time(digits: &[u8]) -> bool {
    let number = |at: usize| {
        digits
            .get(at..at + 2)
            .map_or(0, |pair| (pair[0] - b'0') * 10 + pair[1] - b'0')
    };
    let is_day =
        digits.starts_with(b"20") && (1..=12).contains(&number(4)) && (1..=31).contains(&number(6));
    is_day && digits.len() <= 14 && number(8) < 24 && number(10) < 60 && number(12) < 60
}

/// Accounts and numbers with letters in them, wherever they start in a word.
fn inside_words(text: &[u8]) -> Vec<(usize, usize)> {
    let places: Vec<usize> = (0..text.len())
        .filter(|at| text[*at].is_ascii_alphanumeric())
        .collect();
    let letters: Vec<u8> = places
        .iter()
        .map(|at| text[*at].to_ascii_uppercase())
        .collect();
    let mut spots = Vec::new();
    for start in 0..letters.len() {
        let rest = &letters[start..];
        // The parts of an account can have signs between them, but not much else.
        let mut add = |length: usize, kind: Kind, widest: usize| {
            if let Some(value) = rest.get(..length) {
                let (from, to) = (places[start], places[start + length - 1] + 1);
                // Spaces join the parts of a number, and not the letters of sentences.
                let digits = text[from..to]
                    .iter()
                    .filter(|byte| byte.is_ascii_digit())
                    .count();
                let is_word = kind == Kind::Iban || !text[from..to].contains(&b' ') || digits >= 3;
                if to - from <= widest && is_word && passes(kind, value) {
                    spots.push((from, to));
                }
            }
        };
        if let Some(length) = rest
            .get(..2)
            .and_then(|country| iban_length(&[country[0], country[1]]))
        {
            add(length, Kind::Iban, length * 3 / 2);
        }
        for (kind, length) in [
            (Kind::ItCf, 16),
            (Kind::PtCc, 12),
            (Kind::EsDni, 9),
            (Kind::IePps, 9),
            (Kind::IePps, 8),
            (Kind::FrNir, 15),
            (Kind::FiHetu, 11),
            (Kind::SePnr, 12),
        ] {
            add(length, kind, length + 4);
        }
    }
    spots
}

/// Puts a star in the place of every letter and digit of what is found, also
/// when only some kinds were asked for. It takes more than what the search finds,
/// because a name has other words right next to a value.
pub(crate) fn masked(text: &[u8]) -> Vec<u8> {
    let mut spots = Spots(Vec::new());
    detect::scan(text, Kinds::all(), Context::NAME, &mut spots);
    let mut spots = spots.0;
    spots.extend(around_signs(text));
    spots.extend(long_numbers(text));
    spots.extend(inside_words(text));
    let mut masked = text.to_vec();
    for (start, end) in spots {
        for byte in &mut masked[start..end] {
            if byte.is_ascii_alphanumeric() || *byte >= 0x80 {
                *byte = b'*';
            }
        }
    }
    masked
}

/// A name with what is found in it masked, and with escapes for all that is not
/// plain to see.
pub(crate) fn shown(text: &[u8]) -> String {
    escaped(&masked(text))
}

/// Writes control characters, characters that are invisible or reorder text,
/// and bytes that are not UTF-8 as escapes.
fn escaped(bytes: &[u8]) -> String {
    let mut text = String::new();
    for chunk in bytes.utf8_chunks() {
        for character in chunk.valid().chars() {
            if character.is_control() || deceives(character) {
                text.extend(character.escape_default());
            } else {
                text.push(character);
            }
        }
        for byte in chunk.invalid() {
            let _ = write!(text, "\\x{byte:02x}");
        }
    }
    text
}

fn deceives(character: char) -> bool {
    matches!(
        character,
        '\u{ad}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180e}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{fff0}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e0fff}'
    )
}

impl Name {
    /// The file and the way to it, such as `backup.zip!/shop.sql`, as it is on
    /// the disk. Only for comparing.
    pub(crate) fn raw(&self) -> Vec<u8> {
        let mut all = self.file.as_os_str().as_encoded_bytes().to_vec();
        if let Some(path) = self
            .commit
            .as_ref()
            .and_then(|commit| commit.path.as_deref())
        {
            all.push(b'/');
            all.extend_from_slice(path);
        }
        for member in &self.inside {
            all.extend_from_slice(b"!/");
            all.extend_from_slice(member);
        }
        all
    }

    /// The same, fit to show.
    pub(crate) fn shown(&self) -> String {
        shown(&self.raw())
    }

    pub(crate) fn is_masked(&self) -> bool {
        let raw = self.raw();
        masked(&raw) != raw
    }
}

impl Place {
    /// Where it is, for people, without the lines.
    pub(crate) fn shown(&self) -> String {
        match self {
            Self::Name => "name".to_owned(),
            Self::Text => "text".to_owned(),
            Self::Message => "message".to_owned(),
            Self::Column {
                table,
                name,
                number,
            } => {
                let name = name.as_ref().map(|name| shown(name.as_bytes()));
                let column = match &name {
                    Some(name) if table.is_some() => format!("column {name}"),
                    Some(name) => format!("column {number} ({name})"),
                    None => format!("column {number}"),
                };
                match table {
                    Some(table) => format!("table {}, {column}", shown(table.as_bytes())),
                    None => column,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_in_a_name_is_masked() {
        for (name, expected) in [
            ("bsn-999900055.pdf", "bsn-*********.pdf"),
            ("999900055", "*********"),
            ("t999900055x", "t*********x"),
            (
                "mail/ada.kestrel@made-up-mail.eu.mbox",
                "mail/***.*******@****-**-****.**.****",
            ),
            ("NL73 TEST 0000 0001 23.csv", "**** **** **** **** **.csv"),
            ("klantNL73TEST0000000123.txt", "klant******************.txt"),
            ("06-12345678.txt", "**-********.txt"),
            (
                "backup-ada.kestrel@made-up-mail.eu-2026/a",
                "******-***.*******@****-**-****.**-****/a",
            ),
            // In a name, too much is better than too little: these digits and the letter
            // behind them are a number of Ireland that is written with a space.
            ("'+31612345678' is not in", "'+***********' *s not in"),
            ("ada@localhost", "***@*********"),
            ("xRSSMRA85T10A562Sx", "x****************x"),
            ("999 90/00.55", "*** **/**.**"),
            ("shop-2026.sql", "shop-2026.sql"),
            ("shop-2026-12-28_10-30.sql", "shop-2026-12-28_10-30.sql"),
            ("20261228103000.log", "20261228103000.log"),
            ("react@18.2.0/index.js", "react@18.2.0/index.js"),
            ("@types/node", "@types/node"),
            ("klant010100A013V", "klant***********"),
            ("klant311299Y1236", "klant***********"),
            ("no010100A013V.txt", "no***********.txt"),
            ("klantKST DAA 80A01 H501A", "klant*** *** ***** *****"),
            ("klantX 1234567 L", "klant* ******* *"),
            ("klant1234567 T", "klant******* *"),
            ("klant200112121231", "klant************"),
        ] {
            assert_eq!(shown(name.as_bytes()), expected);
        }
    }

    #[test]
    fn escapes_what_a_terminal_would_obey_or_hide() {
        assert_eq!(shown(b"a\nb\x1b[31m"), "a\\nb\\u{1b}[31m");
        assert_eq!(
            shown("\u{202e}gpj.exe\u{200b}".as_bytes()),
            "\\u{202e}gpj.exe\\u{200b}"
        );
        assert_eq!(shown(b"a\xffb"), "a\\xffb");
    }
}
