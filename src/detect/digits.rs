//! Bank accounts, cards and the numbers that a country gives to a person.

use super::example::is_example;
use super::{Hit, LONGEST_WORD, Line, Sink, Strength, is_word, separator};
use crate::check::{self, passes};
use crate::kind::{Kind, Kinds};
use crate::label::Label;

/// The longest number without separators, that of a card.
const LONGEST_NUMBER: usize = 19;
/// The most parts a number is written in.
const MOST_PARTS: usize = 9;

/// How a number is written: the lengths of its parts, the kinds that are
/// written so, and those of them that no other number looks like, so that the
/// form and the check are enough.
struct Form {
    parts: &'static [usize],
    kinds: Kinds,
    certain: Kinds,
}

impl Form {
    /// Whether people write these signs between the parts: the same everywhere, or
    /// another one next to the date of birth and in front of the last letter.
    fn fits(&self, signs: &[u8]) -> bool {
        let same = match self.parts {
            [2, 2, 2, 3 | 4, ..] | [2, 3, 3, 1] | [4, 2, 2, 4] => &signs[..2],
            [4, 2, 2, 2] => &signs[1..],
            [6, 3, 2] => &signs[..1],
            _ => signs,
        };
        let is_wide = |sign: &u8| *sign & WIDE != 0;
        same.iter().all(|sign| *sign == same[0])
            && (self.parts.len() == 2 || !signs.iter().any(is_wide))
    }

    /// The kinds for which these signs leave no doubt. A date with two numbers
    /// behind it can be an order as well.
    fn certain(&self, signs: &[u8]) -> Kinds {
        let is_usual = match self.parts {
            [6, 3, 2] => signs == b"-.",
            [2, 2, 2, 3, 2] => signs == b"..-.",
            [2, 3, 4] => signs == b"..",
            [1, 7, 1] | [1, 8] => signs[0] == b'-',
            _ => true,
        };
        if is_usual { self.certain } else { NONE }
    }
}

const fn form(parts: &'static [usize], kinds: Kinds, certain: Kinds) -> Form {
    Form {
        parts,
        kinds,
        certain,
    }
}

const fn one(kind: Kind) -> Kinds {
    Kinds::only(kind)
}

const NONE: Kinds = Kinds::NONE;

/// The longest forms come first, so that a part of a number is never taken for
/// a whole one.
const FORMS: &[Form] = &[
    form(&[3, 3, 5, 5], one(Kind::ItCf), one(Kind::ItCf)),
    form(&[6, 5, 5], one(Kind::ItCf), one(Kind::ItCf)),
    form(&[6, 10], one(Kind::ItCf), one(Kind::ItCf)),
    form(&[11, 5], one(Kind::ItCf), one(Kind::ItCf)),
    form(&[4, 4, 4, 4, 3], one(Kind::Card), one(Kind::Card)),
    form(&[4, 4, 4, 4], one(Kind::Card), one(Kind::Card)),
    form(&[4, 6, 5], one(Kind::Card), one(Kind::Card)),
    form(&[4, 6, 4], one(Kind::Card), one(Kind::Card)),
    form(&[1, 2, 2, 2, 3, 3, 2], one(Kind::FrNir), one(Kind::FrNir)),
    form(&[1, 2, 2, 2, 3, 3], one(Kind::FrNir), NONE),
    form(&[13, 2], one(Kind::FrNir), one(Kind::FrNir)),
    form(&[2, 2, 2, 3, 2], one(Kind::BeNrn), one(Kind::BeNrn)),
    form(&[6, 3, 2], one(Kind::BeNrn), one(Kind::BeNrn)),
    form(&[6, 5], one(Kind::BeNrn), NONE),
    form(&[2, 3, 3, 3], one(Kind::DeIdnr), NONE),
    form(&[2, 3, 3, 1], one(Kind::EsDni), one(Kind::EsDni)),
    form(&[2, 3, 4], one(Kind::EsDni), one(Kind::EsDni)),
    form(&[4, 2, 2, 4], one(Kind::SePnr), NONE),
    form(
        &[2, 2, 2, 4],
        one(Kind::CzRc).with(Kind::DkCpr).with(Kind::SePnr),
        NONE,
    ),
    form(&[2, 2, 2, 5], one(Kind::BeNrn), NONE),
    form(&[2, 2, 2, 3], one(Kind::NlBsn), NONE),
    form(&[8, 1, 3], one(Kind::PtCc), one(Kind::PtCc)),
    form(&[3, 3, 3], one(Kind::NlBsn).with(Kind::PtNif), NONE),
    form(&[4, 2, 3], one(Kind::NlBsn), NONE),
    form(&[4, 6], one(Kind::AtSvnr), NONE),
    form(&[4, 2, 2, 2], one(Kind::AtSvnr), NONE),
    form(
        &[6, 4],
        one(Kind::CzRc).with(Kind::DkCpr).with(Kind::SePnr),
        NONE,
    ),
    form(&[6, 3], one(Kind::CzRc), NONE),
    form(&[8, 4], one(Kind::SePnr).with(Kind::PtCc), NONE),
    form(&[1, 7, 1], one(Kind::EsDni), one(Kind::EsDni)),
    form(&[1, 8], one(Kind::EsDni), one(Kind::EsDni)),
    form(&[8, 1], one(Kind::EsDni), NONE),
    form(&[7, 1], one(Kind::IePps), NONE),
    form(&[7, 2], one(Kind::IePps), NONE),
];

/// Which lengths the second part of a number can have, as bits, by that of the
/// first.
const FOLLOWS: [u16; 14] = {
    let mut follows = [0; 14];
    let mut at = 0;
    while at < FORMS.len() {
        follows[FORMS[at].parts[0]] |= 1 << FORMS[at].parts[1];
        at += 1;
    }
    follows
};

/// Kinds that are written without separators, by the length of the number.
fn unbroken(word: &[u8]) -> Kinds {
    if word.iter().all(u8::is_ascii_digit) {
        return match word.len() {
            8 => one(Kind::NlBsn),
            9 => one(Kind::NlBsn).with(Kind::PtNif).with(Kind::CzRc),
            10 => one(Kind::AtSvnr)
                .with(Kind::CzRc)
                .with(Kind::DkCpr)
                .with(Kind::SePnr),
            11 => one(Kind::BeNrn).with(Kind::DeIdnr).with(Kind::PlPesel),
            12 => one(Kind::SePnr),
            13 | 15 => one(Kind::Card).with(Kind::FrNir),
            14 | 16..=19 => one(Kind::Card),
            _ => NONE,
        };
    }
    match word.len() {
        8 => one(Kind::IePps),
        9 => one(Kind::IePps).with(Kind::EsDni),
        11 => one(Kind::FiHetu),
        12 => one(Kind::PtCc),
        13 | 15 => one(Kind::FrNir),
        16 => one(Kind::ItCf),
        _ => NONE,
    }
}

/// Forms without separators that no other word looks like.
const CERTAIN_WORDS: Kinds = Kinds::only(Kind::FiHetu).with(Kind::ItCf);

/// Numbers that say nothing at all without a label, because nearly everything
/// of that length passes.
fn needs_label(kind: Kind, length: usize) -> bool {
    matches!(
        (kind, length),
        (Kind::NlBsn, 8) | (Kind::CzRc, 9) | (Kind::FrNir, 13) | (Kind::Card, 13 | 14)
    )
}

/// The kinds by how few random numbers of their length pass the check.
const RAREST: [Kind; 16] = [
    Kind::FrNir,
    Kind::BeNrn,
    Kind::PtCc,
    Kind::ItCf,
    Kind::FiHetu,
    Kind::DeIdnr,
    Kind::EsDni,
    Kind::IePps,
    Kind::AtSvnr,
    Kind::PlPesel,
    Kind::CzRc,
    Kind::SePnr,
    Kind::NlBsn,
    Kind::PtNif,
    Kind::Card,
    Kind::DkCpr,
];

/// The kinds whose check says enough to judge a whole column by.
fn checked(kinds: Kinds, value: &[u8]) -> Kinds {
    let is_number = value.iter().all(u8::is_ascii_digit);
    let unchecked = match value.len() {
        9 if is_number => one(Kind::CzRc),
        10 => one(Kind::DkCpr),
        13 => one(Kind::FrNir),
        _ => NONE,
    };
    kinds.without(unchecked)
}

struct Parts {
    /// Start and end of each part in the text.
    places: [(usize, usize); MOST_PARTS],
    count: usize,
    /// The separator behind each part.
    signs: [u8; MOST_PARTS],
}

impl Parts {
    fn read(text: &[u8], start: usize, end: usize) -> Self {
        let mut parts = Self {
            places: [(start, end); MOST_PARTS],
            count: 1,
            signs: [0; MOST_PARTS],
        };
        let mut at = end;
        while parts.count < MOST_PARTS {
            // A plus is written in the numbers of people over a hundred.
            let gap = match text.get(at) {
                Some(b'+') => 1,
                Some(_) => separator(&text[at..]),
                None => 0,
            };
            if gap == 0 {
                break;
            }
            let length = text[at + gap..]
                .iter()
                .take(LONGEST_WORD)
                .take_while(|byte| is_word(**byte))
                .count();
            if length == 0 {
                break;
            }
            parts.signs[parts.count - 1] = kind_of_sign(&text[at..at + gap]);
            parts.places[parts.count] = (at + gap, at + gap + length);
            parts.count += 1;
            at += gap + length;
        }
        parts
    }

    fn lengths(&self) -> impl Iterator<Item = usize> {
        self.places[..self.count]
            .iter()
            .map(|(start, end)| end - start)
    }

    fn joined(&self, text: &[u8], count: usize) -> Vec<u8> {
        self.places[..count]
            .iter()
            .flat_map(|(start, end)| &text[*start..*end])
            .map(u8::to_ascii_uppercase)
            .collect()
    }
}

/// Marks a sign with a space on both sides.
const WIDE: u8 = 0x80;

/// The same byte for all the separators that look alike.
fn kind_of_sign(separator: &[u8]) -> u8 {
    match separator {
        [0xa0] => b' ',
        [0xad] => b'-',
        [sign] => *sign,
        [b' ', sign, b' '] => sign | WIDE,
        [0xe2, ..] => b'-',
        _ => b' ',
    }
}

impl Line<'_> {
    /// Looks for a number that starts with this word, and returns its end.
    pub(super) fn number(
        &mut self,
        start: usize,
        end: usize,
        sink: &mut impl Sink,
    ) -> Option<usize> {
        let word = &self.text[start..end];
        if word[0].is_ascii_alphabetic() {
            if let Some(found) = self.iban(start, end, sink) {
                return Some(found);
            }
            if word.len() < 5 && word.len() != 1 {
                return None;
            }
        }
        if word.len() > LONGEST_NUMBER {
            return None;
        }
        if let Some(found) = self.behind_letters(start, end, sink) {
            return Some(found);
        }
        self.unbroken_number(start, end, sink)
            .or_else(|| self.written_number(start, end, sink))
    }

    /// A number whose first parts are letters only, as in `X-1234567-L`. The search
    /// starts at the first digit, so these are looked for backwards.
    fn behind_letters(&mut self, start: usize, end: usize, sink: &mut impl Sink) -> Option<usize> {
        let word = &self.text[start..end];
        let digits = word.iter().take_while(|byte| byte.is_ascii_digit()).count();
        let (first, length) = self.letters_before(start)?;
        let letters = &self.text[first..first + length];
        match (length, digits) {
            (1, 7)
                if word.len() <= 8
                    && matches!(letters[0].to_ascii_uppercase(), b'K'..=b'M' | b'X'..=b'Z') =>
            {
                self.written_number(first, first + 1, sink)
            }
            (2, 2) if letters.iter().all(u8::is_ascii_uppercase) => {
                self.iban(first, first + 2, sink)
            }
            (3, 2) if word.len() == 5 => match self.letters_before(first)? {
                (first, 3) => self.written_number(first, first + 3, sink),
                _ => None,
            },
            (6, 2) if matches!(word.len(), 5 | 10) => self.written_number(first, first + 6, sink),
            _ => None,
        }
    }

    /// Where the word right before this place starts and how long it is, when it has
    /// only letters.
    fn letters_before(&self, at: usize) -> Option<(usize, usize)> {
        let before = &self.text[..at];
        let before = before.strip_suffix(b"\xc2\xa0").or_else(|| {
            Some(
                before
                    .split_last()
                    .filter(|(sign, _)| matches!(sign, b' ' | b'-' | b'.' | b'/'))?
                    .1,
            )
        })?;
        let length = before
            .iter()
            .rev()
            .take(7)
            .take_while(|byte| byte.is_ascii_alphabetic())
            .count();
        let start = before.len() - length;
        let is_whole = !before[..start]
            .last()
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte >= 0x80);
        (is_whole && length > 0).then_some((start, length))
    }

    /// An IBAN, in one word or in groups. A currency can stick to its end, as in
    /// the statements of banks.
    fn iban(&mut self, start: usize, end: usize, sink: &mut impl Sink) -> Option<usize> {
        let word = &self.text[start..end];
        if !self.kinds.has(Kind::Iban)
            || word.len() != 2 && (word.len() < 4 || !word[2..4].iter().all(u8::is_ascii_digit))
        {
            return None;
        }
        let country = [word[0].to_ascii_uppercase(), word[1].to_ascii_uppercase()];
        let length = check::iban_length(&country)?;
        let with_currency =
            word.len() == length + 3 && word[length..].iter().all(u8::is_ascii_uppercase);
        let (value, end) = if word.len() == length || with_currency {
            (word[..length].to_ascii_uppercase(), start + length)
        } else if word.len() < length {
            let mut parts = self.groups(start, end, length)?;
            let end = parts.1;
            parts.0.make_ascii_uppercase();
            (parts.0, end)
        } else {
            return None;
        };
        if !passes(Kind::Iban, &value) || self.is_part_of_code(start, end) {
            return None;
        }
        let written = &self.text[start..end];
        let is_hexadecimal = written.iter().all(u8::is_ascii_hexdigit)
            && written[0].is_ascii_lowercase()
            && !self.label(start, end).says(Kind::Iban);
        // `NO 12` is the number of something more often than the start of an account.
        let is_loose =
            word.len() == 2 && country == *b"NO" && !self.label(start, end).says(Kind::Iban);
        let strength = if is_example(Kind::Iban, &value) {
            Strength::Example
        } else if is_hexadecimal || is_loose {
            // The number of a session, by chance.
            Strength::Possible
        } else {
            Strength::Sure
        };
        sink.hit(Hit {
            kind: Kind::Iban,
            start,
            end,
            strength,
        });
        Some(end)
    }

    /// The groups from here on that have this length together.
    fn groups(&self, start: usize, end: usize, length: usize) -> Option<(Vec<u8>, usize)> {
        let mut value = self.text[start..end].to_vec();
        let mut at = end;
        while value.len() < length {
            let gap = separator(&self.text[at..]);
            let count = self.text[at + gap..]
                .iter()
                .take(length)
                .take_while(|byte| byte.is_ascii_alphanumeric())
                .count();
            if gap == 0 || count == 0 || value.len() + count > length {
                return None;
            }
            value.extend_from_slice(&self.text[at + gap..at + gap + count]);
            at += gap + count;
        }
        Some((value, at))
    }

    fn unbroken_number(&mut self, start: usize, end: usize, sink: &mut impl Sink) -> Option<usize> {
        let word = &self.text[start..end];
        // The country in front of the number for the tax.
        let (start, word) = match word {
            [b'E', b'S', rest @ ..] | [b'P', b'T', rest @ ..] if rest.len() == 9 => {
                (start + 2, rest)
            }
            _ => (start, word),
        };
        let kinds = unbroken(word).and(self.kinds);
        if kinds.is_empty() || self.is_part_of_number(start, end) {
            return None;
        }
        let mut value = [0; LONGEST_NUMBER];
        let value = &mut value[..word.len()];
        value.copy_from_slice(word);
        value.make_ascii_uppercase();
        let value = &*value;
        let passed: Kinds = kinds.iter().filter(|kind| passes(*kind, value)).collect();
        let counted = checked(kinds, value);
        // Organizations have numbers with the same check, and theirs start so.
        let is_organization = value.len() == 9 && value[0] == b'8';
        let passed_here = if is_organization {
            passed.without(one(Kind::NlBsn))
        } else {
            passed
        };
        if passed.is_empty() {
            sink.counted(counted, NONE, value, start);
            return None;
        }
        let label = self.label(start, end);
        // The number of a session can look like an Italian code by chance.
        let is_hexadecimal = value.len() > 12 && value.iter().all(u8::is_ascii_hexdigit);
        let found = Found {
            start,
            end,
            value,
            passed,
            certain: if is_hexadecimal {
                NONE
            } else {
                CERTAIN_WORDS.and(passed)
            },
        };
        let is_named = matches!(label, Label::Is(named) if !named.and(passed).is_empty());
        if !is_named && self.is_part_of_code(start, end) {
            return None;
        }
        if !is_named && !found.is_example() {
            sink.counted(counted, passed_here.and(counted), value, start);
        }
        found.tell(label, sink).then_some(end)
    }

    fn written_number(&mut self, start: usize, end: usize, sink: &mut impl Sink) -> Option<usize> {
        // Nothing in the table starts with another length.
        if !matches!(end - start, 1..=4 | 6..=8 | 11 | 13) || !self.may_have_parts(start, end) {
            return None;
        }
        let parts = Parts::read(self.text, start, end);
        if let Some(end) = self.finnish(start, &parts, sink) {
            return Some(end);
        }
        let lengths: Vec<usize> = parts.lengths().collect();
        if lengths.len() < 2 {
            return None;
        }
        for form in FORMS {
            let count = form.parts.len();
            // Nearly all forms end here, before anything is compared in full.
            if form.parts[0] != lengths[0] || count > lengths.len() || form.parts[1] != lengths[1] {
                continue;
            }
            let kinds = form.kinds.and(self.kinds);
            if kinds.is_empty()
                || !lengths.starts_with(form.parts)
                || self.goes_on(&parts, form, start)
            {
                continue;
            }
            let value = parts.joined(self.text, count);
            if form.parts == [1, 7, 1] && value[0].is_ascii_digit() {
                // A decimal and a letter, as in the drawings of a web page.
                continue;
            }
            let value = with_sign(&value, form, parts.signs[0]);
            let passed: Kinds = kinds.iter().filter(|kind| passes(*kind, &value)).collect();
            if passed.is_empty() {
                continue;
            }
            let end = parts.places[count - 1].1;
            let found = Found {
                start,
                end,
                value: &value,
                passed,
                certain: form.certain(&parts.signs[..count - 1]).and(passed),
            };
            let label = self.label(start, end);
            // `1234567 a` is the start of a sentence more often than a number.
            let is_loose = parts.signs[0] == b' ' && matches!(form.parts, [7 | 8, 1 | 2]);
            if is_loose && !passed.iter().any(|kind| label.says(kind)) {
                continue;
            }
            if found.tell(label, sink) {
                return Some(end);
            }
        }
        None
    }

    /// Whether the length of the second part can follow that of the first, which is
    /// how most dates and versions are told apart at once.
    fn may_have_parts(&self, start: usize, end: usize) -> bool {
        let rest = &self.text[end..];
        let gap = match rest.first() {
            Some(b'+') => 1,
            Some(_) => separator(rest),
            None => 0,
        };
        let next = rest[gap..]
            .iter()
            .take(15)
            .take_while(|byte| is_word(**byte))
            .count();
        gap > 0 && FOLLOWS[end - start] >> next & 1 == 1
    }

    /// The Finnish code has a separator that belongs to it.
    fn finnish(&mut self, start: usize, parts: &Parts, sink: &mut impl Sink) -> Option<usize> {
        let is_form = parts.count >= 2 && parts.lengths().take(2).eq([6, 4]);
        if !is_form || !self.kinds.has(Kind::FiHetu) || !matches!(parts.signs[0], b'-' | b'+') {
            return None;
        }
        let mut value = parts.joined(self.text, 2);
        value.insert(6, parts.signs[0]);
        if !passes(Kind::FiHetu, &value) {
            return None;
        }
        let end = parts.places[1].1;
        let passed = one(Kind::FiHetu);
        let label = self.label(start, end);
        // A date and four digits are more often something else, such as an order.
        let is_only_digits = value[10].is_ascii_digit();
        if is_only_digits && !matches!(label, Label::None) && !label.says(Kind::FiHetu) {
            return None;
        }
        let found = Found {
            start,
            end,
            value: &value,
            passed,
            certain: if is_only_digits { NONE } else { passed },
        };
        found.tell(label, sink).then_some(end)
    }

    /// Whether the word is only the start or the end of a decimal, or belongs to a
    /// mail address.
    fn is_part_of_number(&self, start: usize, end: usize) -> bool {
        let (before, after) = (&self.text[..start], &self.text[end..]);
        // A whole number as pandas and spreadsheets write it: `999900055.0`.
        let decimals = match after {
            [b'.', b'0', b'0', rest @ ..] | [b'.', b'0', rest @ ..] => rest,
            _ => after,
        };
        let is_whole = decimals.len() < after.len()
            && !matches!(decimals, [b'0'..=b'9', ..] | [b'.', b'0'..=b'9', ..]);
        matches!(before, [.., b'0'..=b'9', b'.'])
            || !is_whole && matches!(after, [b'.', b'0'..=b'9', ..])
            || matches!(after, [b'@', ..])
    }

    /// Whether signs join the word to other numbers, as in the code of an order.
    fn is_part_of_code(&self, start: usize, end: usize) -> bool {
        let (before, after) = (&self.text[..start], &self.text[end..]);
        let next = after.get(1..).unwrap_or_default();
        let mut next = next.iter().take_while(|byte| byte.is_ascii_alphanumeric());
        let is_joined_after = matches!(after, [b'-' | b'_', ..]) && next.any(u8::is_ascii_digit);
        let part = before.split_last().map_or(&[][..], |(_, rest)| rest);
        let part = part
            .rsplit(|byte| !byte.is_ascii_alphanumeric())
            .next()
            .unwrap_or_default();
        // Four letters can be a part of a UUID as well.
        let is_code = part.iter().any(u8::is_ascii_digit)
            || part.len() == 4 && part.iter().all(u8::is_ascii_hexdigit);
        let is_joined_before = matches!(before, [.., b'-' | b'_']) && is_code;
        !self.context.is_name && (is_joined_before || is_joined_after)
    }

    /// Whether the number goes on before or behind the form, or the same separator
    /// does with another part of the same length, as in a table of numbers.
    fn goes_on(&self, parts: &Parts, form: &Form, start: usize) -> bool {
        let count = form.parts.len();
        let sign = parts.signs[0];
        if !form.fits(&parts.signs[..count - 1]) {
            return true;
        }
        if self.context.is_name {
            return false;
        }
        let is_joined = |sign: u8| matches!(sign, b'-' | b'.' | b'/' | b'_');
        if count < parts.count {
            let next = parts.signs[count - 1];
            let length = parts.places[count].1 - parts.places[count].0;
            let goes_on = is_joined(next) && self.text[parts.places[count].0].is_ascii_digit();
            if goes_on
                || next == sign
                    && length == form.parts[count - 1]
                    && is_digits(self.text, parts.places[count])
            {
                return true;
            }
        }
        let before = &self.text[..start];
        let Some((&last, rest)) = before.split_last() else {
            return false;
        };
        let digits = rest
            .iter()
            .rev()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        digits > 0 && (is_joined(last) || last == sign && digits == form.parts[0])
    }
}

fn is_digits(text: &[u8], (start, end): (usize, usize)) -> bool {
    text[start..end].iter().all(u8::is_ascii_digit)
}

/// Swedish and Danish numbers are not written with a slash, and Czech ones only
/// with one. A value in the wrong notation gets a sign that no check accepts.
fn with_sign(value: &[u8], form: &Form, sign: u8) -> Vec<u8> {
    let mut value = value.to_vec();
    let sign = sign & !WIDE;
    if form.parts == [8, 4] && !matches!(sign, b'-' | b'+' | b' ')
        || form.parts == [6, 3] && sign != b'/'
    {
        value.push(sign);
    }
    value
}

struct Found<'value> {
    start: usize,
    end: usize,
    value: &'value [u8],
    passed: Kinds,
    certain: Kinds,
}

impl Found<'_> {
    fn is_example(&self) -> bool {
        self.passed.iter().any(|kind| is_example(kind, self.value))
    }

    /// Passes the value on with the kinds that it can be, and returns whether
    /// there are any.
    fn tell(&self, label: Label, sink: &mut impl Sink) -> bool {
        let named = match label {
            Label::Is(kinds) => kinds.and(self.passed),
            _ => NONE,
        };
        let known = || {
            self.passed
                .iter()
                .filter(|kind| is_example(*kind, self.value))
                .collect()
        };
        let possible = || {
            let kinds = self.passed.iter();
            kinds
                .filter(|kind| !needs_label(*kind, self.value.len()))
                .collect()
        };
        let (kinds, strength) = if self.is_example() {
            (known(), Strength::Example)
        } else if !named.is_empty() {
            (named, Strength::Sure)
        } else if !self.certain.is_empty() {
            (self.certain, Strength::Sure)
        } else if label == Label::Other {
            (NONE, Strength::Possible)
        } else {
            (possible(), Strength::Possible)
        };
        // A number is one thing: the one that the fewest others pass for.
        let kind = RAREST.iter().copied().find(|kind| kinds.has(*kind));
        if let Some(kind) = kind {
            sink.hit(Hit {
                kind,
                start: self.start,
                end: self.end,
                strength,
            });
        }
        kind.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::{Context, scan};

    const NUMBERS: &[(Kind, &str)] = &[
        (Kind::Card, "4000000000000000006"),
        (Kind::Card, "4000000000000101"),
        (Kind::Card, "378282246310005"),
        (Kind::Card, "30569309025904"),
        (Kind::FrNir, "253072B07300470"),
        (Kind::FrNir, "2550814168025"),
        (Kind::BeNrn, "01020303309"),
        (Kind::DeIdnr, "99012345688"),
        (Kind::EsDni, "99000001C"),
        (Kind::EsDni, "X9900001L"),
        (Kind::ItCf, "ZRKQBB01A01Z999I"),
        (Kind::PtCc, "990000011AB6"),
        (Kind::NlBsn, "999900055"),
        (Kind::PtNif, "123456789"),
        (Kind::AtSvnr, "9990010101"),
        (Kind::CzRc, "8803200021"),
        (Kind::CzRc, "991231123"),
        (Kind::DkCpr, "0101000123"),
        (Kind::SePnr, "8803200016"),
        (Kind::SePnr, "198803200016"),
        (Kind::IePps, "6433435F"),
        (Kind::IePps, "6433435FT"),
    ];

    struct First(Option<Hit>);

    impl Sink for First {
        fn hit(&mut self, hit: Hit) {
            self.0.get_or_insert(hit);
        }
        fn counted(&mut self, _: Kinds, _: Kinds, _: &[u8], _: usize) {}
    }

    /// A form that the search never comes to would find nothing and fail nothing.
    #[test]
    fn every_form_is_found_as_a_whole() {
        for form in FORMS {
            let length: usize = form.parts.iter().sum();
            for kind in form.kinds.iter() {
                let mut numbers = NUMBERS
                    .iter()
                    .filter(|(of, number)| *of == kind && number.len() == length);
                let is_found = numbers.any(|(_, number)| {
                    let mut at = 0;
                    let part = |length: &usize| {
                        at += length;
                        &number[at - length..at]
                    };
                    let parts: Vec<&str> = form.parts.iter().map(part).collect();
                    [" ", "-", ".", "/"].iter().any(|sign| {
                        let value = parts.join(sign);
                        let context = Context {
                            label: Label::Is(one(kind)),
                            ..Context::TEXT
                        };
                        let mut first = First(None);
                        scan(value.as_bytes(), Kinds::all(), context, &mut first);
                        first.0.is_some_and(|hit| {
                            hit.kind == kind && hit.start == 0 && hit.end == value.len()
                        })
                    })
                });
                assert!(is_found, "{kind} {:?}", form.parts);
            }
        }
    }
}
