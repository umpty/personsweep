//! Finds values in a piece of text.

mod digits;
mod email;
mod example;
mod phone;

use crate::kind::{Kind, Kinds};
use crate::label::{self, Label};

/// The longest run of letters and digits that is looked at. Longer ones are
/// encoded data.
const LONGEST_WORD: usize = 40;

/// The shortest value in one word.
const SHORTEST: usize = 8;

/// How certain a value is on its own. A whole column can say more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Strength {
    /// It has the form of its kind and passes the checks, as many other numbers do.
    Possible,
    /// Its form, its check or a label leave no real doubt.
    Sure,
    /// A value that banks and standards print as an example.
    Example,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Hit {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
    pub strength: Strength,
}

/// What is known about a text from outside of it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Context {
    /// What the name of the column says.
    pub label: Label,
    /// Whether the text is one value of a table.
    pub is_cell: bool,
    /// Whether mail addresses in this file are those of its authors.
    pub names_authors: bool,
    /// Whether the text is a name, in which signs join a value to other words.
    pub is_name: bool,
}

impl Context {
    pub(crate) const TEXT: Self = Self {
        label: Label::None,
        is_cell: false,
        names_authors: false,
        is_name: false,
    };
    pub(crate) const NAME: Self = Self {
        is_name: true,
        ..Self::TEXT
    };
}

/// Takes what is found.
pub(crate) trait Sink {
    fn hit(&mut self, hit: Hit);

    /// A number that has the length of these kinds, without separators or a
    /// label. How many of them pass the check tells what a column is.
    fn counted(&mut self, tested: Kinds, passed: Kinds, number: &[u8], start: usize);

    /// Content in base64 was found, which is not decoded: a picture, sound, film or
    /// font that is named, or something else when nothing is named.
    fn encoded(&mut self, _media: Option<&'static str>) {}
}

/// Looks for the kinds in the text, which is one line, one value or a part of
/// it.
pub(crate) fn scan(text: &[u8], kinds: Kinds, context: Context, sink: &mut impl Sink) {
    if !context.is_name {
        data_addresses(text, sink);
    }
    if let Some((plain, places)) = unescaped(text) {
        let mut mapped = Mapped {
            sink,
            places: &places,
        };
        scan_plain(&plain, kinds, context, &mut mapped);
    } else {
        scan_plain(text, kinds, context, sink);
    }
}

/// Passes on what is found in the text without its escapes, at the places that the
/// values have in the text with them.
struct Mapped<'sink, S> {
    sink: &'sink mut S,
    places: &'sink [usize],
}

impl<S: Sink> Sink for Mapped<'_, S> {
    fn hit(&mut self, hit: Hit) {
        self.sink.hit(Hit {
            start: self.places[hit.start],
            end: self.places[hit.end],
            ..hit
        });
    }

    fn counted(&mut self, tested: Kinds, passed: Kinds, number: &[u8], start: usize) {
        self.sink
            .counted(tested, passed, number, self.places[start]);
    }

    fn encoded(&mut self, media: Option<&'static str>) {
        self.sink.encoded(media);
    }
}

/// Tells the sink about every `data:` address with content in base64.
fn data_addresses(text: &[u8], sink: &mut impl Sink) {
    const MARK: &[u8] = b";base64,";
    let mut from = 0;
    while let Some(found) = memchr::memmem::find(&text[from..], MARK) {
        let at = from + found;
        let after = &text[at + MARK.len()..];
        from = at + MARK.len();
        let content = after
            .iter()
            .take_while(|byte| byte.is_ascii_alphanumeric() || b"+/=-_".contains(byte))
            .count();
        if content < 16 {
            continue;
        }
        let before = &text[..at];
        let start = memchr::memmem::rfind(before, b"data:").map_or(at, |data| data + 5);
        let kind = &before[start..];
        sink.encoded(if kind.len() < 80 {
            crate::text::media_of(kind)
        } else {
            None
        });
    }
}

/// The byte that an escape of JSON, HTML or a link stands for, and how long the
/// escape is. Only plain signs are decoded, as a plus or an at sign.
fn escape(text: &[u8]) -> Option<(u8, usize)> {
    let hex = |digits: &[u8]| {
        digits
            .iter()
            .try_fold(0_u32, |all, digit| {
                char::from(*digit)
                    .to_digit(16)
                    .map(|digit| all * 16 + digit)
            })
            .and_then(|value| u8::try_from(value).ok())
    };
    let plain = |byte: u8| (b' '..=b'~').contains(&byte).then_some(byte);
    match text {
        [b'\\', b'/', ..] => Some((b'/', 2)),
        [b'\\', b'u', b'0', b'0', high, low, ..] => {
            hex(&[*high, *low]).and_then(plain).map(|byte| (byte, 6))
        }
        [b'%', high, low, ..] => hex(&[*high, *low])
            .and_then(plain)
            .filter(|byte| *byte != b'%')
            .map(|byte| (byte, 3)),
        [b'&', b'#', b'x' | b'X', rest @ ..] => {
            let digits = rest.iter().take_while(|byte| byte.is_ascii_hexdigit());
            let count = digits.count();
            (rest.get(count) == Some(&b';') && (1..=2).contains(&count))
                .then(|| {
                    hex(&rest[..count])
                        .and_then(plain)
                        .map(|byte| (byte, count + 4))
                })
                .flatten()
        }
        [b'&', b'#', rest @ ..] => {
            let count = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
            let value = std::str::from_utf8(&rest[..count.min(3)])
                .ok()
                .and_then(|digits| digits.parse::<u8>().ok());
            (rest.get(count) == Some(&b';') && (1..=3).contains(&count))
                .then(|| value.and_then(plain).map(|byte| (byte, count + 3)))
                .flatten()
        }
        _ => None,
    }
}

/// The text with its escapes decoded, and where each of its bytes was, with the end
/// behind them. Nothing when there is no escape in it.
fn unescaped(text: &[u8]) -> Option<(Vec<u8>, Vec<usize>)> {
    let mut at = memchr::memchr3(b'\\', b'&', b'%', text)?;
    let mut is_found = false;
    let (mut plain, mut places) = (Vec::new(), Vec::new());
    let mut done = 0;
    loop {
        if let Some((byte, length)) = escape(&text[at..]) {
            is_found = true;
            plain.extend_from_slice(&text[done..at]);
            places.extend(done..at);
            plain.push(byte);
            places.push(at);
            at += length;
            done = at;
        } else {
            at += 1;
        }
        match memchr::memchr3(b'\\', b'&', b'%', &text[at.min(text.len())..]) {
            Some(next) => at += next,
            None => break,
        }
    }
    is_found.then_some(())?;
    plain.extend_from_slice(&text[done..]);
    places.extend(done..=text.len());
    Some((plain, places))
}

fn scan_plain(text: &[u8], kinds: Kinds, context: Context, sink: &mut impl Sink) {
    let mut line = Line {
        text,
        kinds,
        context,
        has_time: None,
    };
    let mut at = 0;
    while let Some(found) = text[at..]
        .iter()
        .position(|byte| CLASS[usize::from(*byte)] & START != 0)
    {
        let start = at + found;
        at = match text[start] {
            b'@' => line.email(start, 1, sink),
            b'%' if matches!(text[start..], [_, b'4', b'0', ..]) => line.email(start, 3, sink),
            // One byte that is encoded for an address.
            b'%' if matches!(&text[start..], [_, high, low, ..] if high.is_ascii_hexdigit() && low.is_ascii_hexdigit()) => {
                start + 3
            }
            b'%' => start + 1,
            _ => line.word(start, at, sink),
        }
        .max(start + 1);
    }
}

const START: u8 = 1;
const WORD: u8 = 2;
const JOINT: u8 = 4;

/// What each byte can be: the start of something to look at, a part of a word, or
/// what joins the parts of a number.
const CLASS: [u8; 256] = {
    let mut class = [0; 256];
    let mut byte = 0_u8;
    loop {
        let is_start = byte.is_ascii_digit() || byte == b'@' || byte == b'%';
        let is_joint = matches!(
            byte,
            b' ' | b'-'
                | b'.'
                | b'/'
                | b'_'
                | b'+'
                | b'('
                | b')'
                | b'&'
                | b'%'
                | 0xa0
                | 0xad
                | 0xc2
                | 0xe2
        );
        class[byte as usize] = if is_start { START } else { 0 }
            | if byte.is_ascii_alphanumeric() {
                WORD
            } else {
                0
            }
            | if is_joint { JOINT } else { 0 };
        if byte == u8::MAX {
            break class;
        }
        byte += 1;
    }
};

fn is_word(byte: u8) -> bool {
    CLASS[usize::from(byte)] & WORD != 0
}

struct Line<'text> {
    text: &'text [u8],
    kinds: Kinds,
    context: Context,
    has_time: Option<bool>,
}

impl Line<'_> {
    /// Looks at the word with the digit at `digit` and returns where to go on.
    /// `from` is where the last one ended.
    fn word(&mut self, digit: usize, from: usize, sink: &mut impl Sink) -> usize {
        let text = self.text;
        let before = text[from..digit]
            .iter()
            .rev()
            .take_while(|byte| is_word(**byte));
        let start = digit - before.count();
        let end = digit
            + text[digit..]
                .iter()
                .take_while(|byte| is_word(**byte))
                .count();
        // Most words are short and stand alone, and nothing is that short.
        let is_joined = text
            .get(end)
            .is_some_and(|byte| CLASS[usize::from(*byte)] & JOINT != 0);
        let has_plus = matches!(text[..digit].last(), Some(b'+' | b'B' | b'b'));
        if end - start > LONGEST_WORD || end - start < SHORTEST && !is_joined && !has_plus {
            return end;
        }
        self.phone(start, digit, sink)
            .or_else(|| self.number(start, end, sink))
            .or_else(|| self.national_phone(start, digit, sink))
            .unwrap_or(end)
    }

    /// The label of the value between the two places.
    fn label(&self, start: usize, end: usize) -> Label {
        label::before(self.text, start)
            .or(label::after(self.text, end))
            .or(self.context.label)
    }

    /// Whether the line has a time in it, as those of logs do.
    fn has_time(&mut self) -> bool {
        *self.has_time.get_or_insert_with(|| {
            let start = &self.text[..self.text.len().min(200)];
            start.windows(8).any(is_time)
        })
    }
}

/// Whether this is a time with seconds, such as `10:00:00`.
pub(crate) fn is_time(text: &[u8]) -> bool {
    let fits = |(byte, form): (&u8, &u8)| match form {
        b':' => *byte == b':',
        _ => byte.is_ascii_digit(),
    };
    text.len() == 8 && text.iter().zip(b"00:00:00").all(fits)
}

/// The length of the separator at the start of this text: one between the parts
/// of a number, also as an entity of HTML or encoded for an address.
fn separator(text: &[u8]) -> usize {
    match text {
        [0xc2, 0xa0 | 0xad, ..] => 2,
        // The first as in `850730 / 1234`.
        [b' ', b'/' | b'-', b' ', ..]
        | [0xe2, 0x80, 0x82..=0x8b | 0x90..=0x95 | 0xaf, ..]
        | [0xe2, 0x88, 0x92, ..]
        | [b'%', b'2', b'0' | b'D' | b'd', ..] => 3,
        // The hard space and the soft hyphen are one byte in the older encoding of Western Europe.
        [b' ' | b'-' | b'.' | b'/' | b'_' | 0xa0 | 0xad, ..] => 1,
        [b'&', ..] => [
            &b"&nbsp;"[..],
            b"&#160;",
            b"&#xa0;",
            b"&#xA0;",
            b"&#45;",
            b"&#x2d;",
            b"&#x2D;",
            b"&shy;",
            b"&ndash;",
            b"&thinsp;",
            b"&#8209;",
            b"&#8211;",
            b"&#8239;",
        ]
        .into_iter()
        .find(|entity| text.starts_with(entity))
        .map_or(0, <[u8]>::len),
        _ => 0,
    }
}

#[cfg(test)]
mod tests;
