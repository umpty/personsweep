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
}

/// Looks for the kinds in the text, which is one line, one value or a part of
/// it.
pub(crate) fn scan(text: &[u8], kinds: Kinds, context: Context, sink: &mut impl Sink) {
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
            b' ' | b'-' | b'.' | b'/' | b'_' | b'+' | b'(' | b')' | b'&' | b'%' | 0xc2 | 0xe2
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
        [b' ' | b'-' | b'.' | b'/' | b'_', ..] => 1,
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
