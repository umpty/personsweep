//! Phone numbers.

use std::sync::LazyLock;

use aho_corasick::AhoCorasick;

use super::{Hit, Line, Sink, Strength, separator};
use crate::kind::{Kind, Kinds};
use crate::label::{self, Label};

/// The countries of the world by the first digits of their numbers.
const COUNTRIES: &str = "1 7 20 211 212 213 216 218 220 221 222 223 224 225 226 227 228 229 230 231 232 233 \
234 235 236 237 238 239 240 241 242 243 244 245 246 247 248 249 250 251 252 253 254 255 256 257 258 260 261 262 \
263 264 265 266 267 268 269 27 290 291 297 298 299 30 31 32 33 34 350 351 352 353 354 355 356 357 358 359 36 370 \
371 372 373 374 375 376 377 378 380 381 382 383 385 386 387 389 39 40 41 420 421 423 43 44 45 46 47 48 49 500 501 \
502 503 504 505 506 507 508 509 51 52 53 54 55 56 57 58 590 591 592 593 594 595 596 597 598 599 60 61 62 63 64 65 \
66 670 672 673 674 675 676 677 678 679 680 681 682 683 685 686 687 688 689 690 691 692 81 82 84 850 852 853 855 \
856 86 880 886 90 91 92 93 94 95 960 961 962 963 964 965 966 967 968 970 971 972 973 974 975 976 977 98 992 993 \
994 995 996 998";

/// How many digits a number has with its country, where that is known better
/// than 8 to 15.
const LENGTHS: &[(&str, usize, usize)] = &[
    ("1", 11, 11),
    ("31", 11, 12),
    ("32", 10, 11),
    ("33", 11, 11),
    ("34", 11, 11),
    ("351", 12, 12),
    ("353", 10, 12),
    ("358", 8, 13),
    ("39", 9, 13),
    ("420", 12, 12),
    ("421", 12, 12),
    ("43", 9, 15),
    ("44", 11, 12),
    ("45", 10, 10),
    ("46", 9, 12),
    ("48", 11, 11),
    ("49", 9, 15),
];

/// Words in front of a number that somebody is called at. They are enough for one
/// with a plus.
const CALLS: &[&str] = &[
    "sms",
    "call",
    "caller",
    "called",
    "callee",
    "calling",
    "dial",
    "dialed",
    "dialled",
    "dialing",
    "fax",
    "to",
    "from",
    "text",
    "contact",
    "customer",
    "client",
    "user",
    "recipient",
    "sender",
    "klant",
    "kunde",
    "naar",
    "van",
    "an",
    "von",
    "bel",
    "belde",
    "whatsapp",
    "signal",
];

/// What is in every word for a phone number.
static WORDS: LazyLock<AhoCorasick> = LazyLock::new(|| {
    let words = [
        "phon", "fon", "tel", "mob", "gsm", "msisdn", "cell", "handy", "portable", "movil",
        "puhelin", "komork", "whatsapp",
    ];
    let search = AhoCorasick::builder()
        .ascii_case_insensitive(true)
        .build(words);
    search.expect("a few short words are not too many")
});

fn is_international(digits: &[u8]) -> bool {
    let digits = String::from_utf8_lossy(digits);
    let known = COUNTRIES
        .split(' ')
        .any(|country| digits.starts_with(country));
    let fits = LENGTHS
        .iter()
        .find(|(country, ..)| digits.starts_with(country))
        .map_or((8..=15).contains(&digits.len()), |(_, least, most)| {
            (*least..=*most).contains(&digits.len())
        });
    // In North America neither the area nor the exchange starts with a zero or one.
    let is_dialled = !digits.starts_with('1')
        || [1, 4].iter().all(|at| {
            digits
                .as_bytes()
                .get(*at)
                .is_some_and(|digit| *digit > b'1')
        });
    // Behind these countries comes no zero, as it does inside of them.
    let has_zero = LENGTHS.iter().any(|(country, ..)| {
        *country != "39"
            && digits
                .strip_prefix(country)
                .is_some_and(|rest| rest.starts_with('0'))
    });
    known && fits && is_dialled && !has_zero && !is_filler(digits.as_bytes())
}

/// Whether this is a day of this century or the last one, as in 20260501.
fn is_day(digits: &[u8]) -> bool {
    digits.len() == 8
        && (digits.starts_with(b"19") || digits.starts_with(b"20"))
        && matches!(
            (digits[4], digits[5]),
            (b'0', b'1'..=b'9') | (b'1', b'0'..=b'2')
        )
        && matches!(digits[6], b'0'..=b'3')
}

fn is_filler(digits: &[u8]) -> bool {
    let last = digits.len().saturating_sub(6);
    digits[last..].iter().all(|digit| *digit == b'0')
}

impl Line<'_> {
    /// Looks for a phone number that starts at this word, and returns its end.
    pub(super) fn phone(
        &mut self,
        start: usize,
        digit: usize,
        sink: &mut impl Sink,
    ) -> Option<usize> {
        if !self.kinds.has(Kind::Phone) || start != digit && start + 1 != digit {
            return None;
        }
        // `%2B` is a plus in an address, and its last letter belongs to the word.
        let before = &self.text[..digit];
        let encoded = matches!(before, [.., b'%', b'2', b'B' | b'b']);
        let plus = encoded || matches!(before, [.., b'+']);
        if start != digit && !encoded {
            return None;
        }
        let begin = digit - if encoded { 3 } else { usize::from(plus) };
        let begin = if matches!(self.text[..begin], [.., b'(']) {
            begin - 1
        } else {
            begin
        };
        let may_be_one = plus || self.has_enough(digit) && self.may_be_named(digit);
        if !may_be_one {
            return None;
        }
        let (mut digits, end) = self.dialled(digit)?;
        if self
            .text
            .get(end)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'@')
        {
            return None;
        }
        let says = matches!(
            label::before(self.text, begin).or(label::after(self.text, end)).or(self.context.label),
            Label::Is(kinds) if kinds.has(Kind::Phone)
        );
        let international = plus && is_international(&digits);
        if !plus && digits.starts_with(b"00") {
            digits.drain(..2);
        }
        let national =
            says && (8..=15).contains(&digits.len()) && !is_filler(&digits) && !is_day(&digits);
        // The sign at the start of a line is that of a difference between files.
        let is_added = plus && begin == 0 && !self.context.is_cell && !self.context.is_name;
        let written = &self.text[digit..end];
        let is_decimal = written
            .iter()
            .filter(|byte| !byte.is_ascii_digit())
            .eq([&b'.']);
        if plus && !says && !is_added {
            let phone = Kinds::only(Kind::Phone);
            let passed = if international && !is_decimal {
                phone
            } else {
                Kinds::NONE
            };
            sink.counted(phone, passed, &digits, begin);
        }
        if !international && !national {
            return None;
        }
        let strength = if says || !is_decimal && self.is_called(begin) {
            Strength::Sure
        } else if is_added {
            return None;
        } else {
            Strength::Possible
        };
        sink.hit(Hit {
            kind: Kind::Phone,
            start: begin,
            end,
            strength,
        });
        Some(end)
    }

    /// Whether one of the last words says that somebody is called.
    fn is_called(&self, begin: usize) -> bool {
        let near = &self.text[begin.saturating_sub(24)..begin];
        let near = String::from_utf8_lossy(near).to_ascii_lowercase();
        let words = near
            .split(|sign: char| !sign.is_alphanumeric())
            .filter(|word| !word.is_empty());
        words.rev().take(2).any(|word| CALLS.contains(&word))
    }

    /// Looks for a number as it is dialled inside a country, such as `06-12345678`.
    /// Without a label it is only possible.
    pub(super) fn national_phone(
        &mut self,
        start: usize,
        digit: usize,
        sink: &mut impl Sink,
    ) -> Option<usize> {
        let is_free = |byte: &u8| !byte.is_ascii_alphanumeric() && !b".-/_+%@".contains(byte);
        let before = &self.text[..digit];
        let is_start = start == digit && before.last().is_none_or(is_free);
        if !self.kinds.has(Kind::Phone) || !is_start || self.text[digit] != b'0' {
            return None;
        }
        let (digits, end) = self.dialled(digit)?;
        if self
            .text
            .get(end)
            .is_some_and(|byte| !is_free(byte) && *byte != b'.')
        {
            return None;
        }
        let mut groups = self.text[digit..end]
            .split(|byte| !byte.is_ascii_digit())
            .filter(|group| !group.is_empty());
        let signs = self.text[digit..end]
            .iter()
            .filter(|byte| !byte.is_ascii_digit());
        let is_code = groups
            .next()
            .is_some_and(|code| (2..=5).contains(&code.len()) && code[1] != b'0');
        let mut rest = groups.peekable();
        let written = &self.text[digit..end];
        let is_date = written.len() >= 10
            && !written[2].is_ascii_digit()
            && !written[5].is_ascii_digit()
            && matches!(&written[6..10], [b'1', b'9', a, b] | [b'2', b'0', a, b] if a.is_ascii_digit() && b.is_ascii_digit());
        let fits = is_code
            && !is_date
            && rest.peek().is_some()
            && rest.all(|group| group.len() >= 2)
            && signs.into_iter().all(|sign| b" -/)".contains(sign))
            && (9..=11).contains(&digits.len())
            && !is_filler(&digits);
        fits.then(|| {
            sink.hit(Hit {
                kind: Kind::Phone,
                start: digit,
                end,
                strength: Strength::Possible,
            });
            end
        })
    }

    /// Whether there are eight digits from here on, with few signs between them.
    fn has_enough(&self, from: usize) -> bool {
        let near = self.text[from..].iter().take(24);
        let near =
            near.take_while(|byte| !byte.is_ascii_alphabetic() && !b":,;=\"'".contains(byte));
        near.filter(|byte| byte.is_ascii_digit()).nth(7).is_some()
    }

    /// Whether anything near says that a number is one of a phone. Nearly all
    /// numbers are done with this one look.
    fn may_be_named(&self, digit: usize) -> bool {
        let near = digit.saturating_sub(label::REACH)..self.text.len().min(digit + label::REACH);
        self.context.label.says(Kind::Phone) || WORDS.is_match(&self.text[near])
    }

    /// The digits from here on, with the signs that people write between them,
    /// and where they end.
    fn dialled(&self, from: usize) -> Option<(Vec<u8>, usize)> {
        let mut digits = Vec::new();
        let (mut at, mut end) = (from, from);
        while let Some(byte) = self.text.get(at) {
            if byte.is_ascii_digit() {
                digits.push(*byte);
                if digits.len() > 17 {
                    return None;
                }
                at += 1;
                end = at;
                continue;
            }
            let gap = match byte {
                b'(' | b')' => 1,
                b'_' => 0,
                _ => separator(&self.text[at..]),
            };
            // Two signs at most between digits, as in `(0)` and `) `.
            if gap == 0 || at - end > 3 {
                break;
            }
            at += gap;
        }
        // The zero in `+31 (0)6` is not dialled with the country.
        let written = &self.text[from..end];
        if let Some(zero) = memchr::memmem::find(written, b"(0)") {
            let count = written[..zero]
                .iter()
                .filter(|byte| byte.is_ascii_digit())
                .count();
            digits.remove(count);
        }
        Some((digits, end))
    }
}
