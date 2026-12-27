//! Makes names fit to show. They can hold personal data themselves, and
//! characters that deceive the reader or control a terminal.

use std::fmt::Write as _;

use crate::detect::{self, Context, Hit, Sink};
use crate::finding::Place;
use crate::kind::Kinds;
use crate::open::Name;

/// The places in a text where something was found, sure or not.
struct Spots(Vec<(usize, usize)>);

impl Sink for Spots {
    fn hit(&mut self, hit: Hit) {
        self.0.push((hit.start, hit.end));
    }

    fn counted(&mut self, _: Kinds, _: Kinds, _: &[u8], _: usize) {}
}

/// All that is written like a mail address, also when something behind it makes
/// it none, as in `ada@example.org.mbox`.
fn addresses(text: &[u8]) -> Vec<(usize, usize)> {
    let is_part =
        |byte: &u8| byte.is_ascii_alphanumeric() || b"._%+'-".contains(byte) || *byte >= 0x80;
    let signs = memchr::memchr_iter(b'@', text).map(|at| (at, 1));
    let encoded = memchr::memmem::find_iter(text, b"%40").map(|at| (at, 3));
    signs
        .chain(encoded)
        .filter_map(|(at, width)| {
            let behind = at + width;
            let before = text[..at]
                .iter()
                .rev()
                .take_while(|byte| is_part(byte))
                .count();
            let after = text[behind..]
                .iter()
                .take_while(|byte| is_part(byte))
                .count();
            let domain = &text[behind..behind + after];
            let has_name = |part: &[u8]| part.len() > 1 && part.iter().all(u8::is_ascii_alphabetic);
            let is_domain = domain.split(|byte| *byte == b'.').skip(1).any(has_name);
            (before > 0 && is_domain).then_some((at - before, behind + after))
        })
        .collect()
}

/// Puts a star in the place of every letter and digit of what is found, also
/// when only some kinds were asked for.
pub(crate) fn masked(text: &[u8]) -> Vec<u8> {
    let mut spots = Spots(Vec::new());
    detect::scan(text, Kinds::all(), Context::NAME, &mut spots);
    spots.0.extend(addresses(text));
    // A number can stick to other letters in a name, as in `t123456782`.
    let is_break = |one: &u8, other: &u8| one.is_ascii_digit() == other.is_ascii_digit();
    let mut start = 0;
    for part in text.chunk_by(is_break) {
        let mut inside = Spots(Vec::new());
        if part[0].is_ascii_digit() {
            detect::scan(part, Kinds::all(), Context::NAME, &mut inside);
        }
        let shifted = inside
            .0
            .into_iter()
            .map(|(from, to)| (start + from, start + to));
        spots.0.extend(shifted);
        start += part.len();
    }
    let mut masked = text.to_vec();
    for (start, end) in spots.0 {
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
            Self::Name => "name of the file".to_owned(),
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
            ("shop-2026.sql", "shop-2026.sql"),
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
