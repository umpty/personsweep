//! What makes a number a number of its kind: lengths, dates and check digits.
//!
//! Every function takes the value without separators, in upper case.

use std::sync::LazyLock;

use crate::kind::Kind;

/// The structure of the national part of an IBAN, from the registry of SWIFT.
/// `4a10n` is four letters and ten digits, `c` is either.
const IBANS: &str = "AD4n4n12c AE3n16n AL8n16c AT5n11n AZ4a20c BA3n3n8n2n BE3n7n2n BG4a4n2n8c BH4a14c \
BI5n5n11n2n BR8n5n10n1a1c BY4c4n16c CH5n12c CR4n14n CY3n5n16c CZ4n16n DE8n10n DJ5n5n11n2n DK4n9n1n \
DO4c20n EE2n14n EG4n4n17n ES4n4n1n1n10n FI3n11n FK2a12n FO4n9n1n FR5n5n11c2n GB4a6n8n GE2a16n \
GI4a15c GL4n9n1n GR3n4n16c GT4c20c HN4a20n HR7n10n HU3n4n1n15n1n IE4a6n8n IL3n3n13n IQ4a3n12n \
IS4n2n6n10n IT1a5n5n12c JO4a4n18c KW4a22c KZ3n13c LB4n20c LC4a24c LI5n12c LT5n11n LU3n13c LV4a13c \
LY3n3n15n MC5n5n11c2n MD2c18c ME3n13n2n MK3n10c2n MN4n12n MR5n5n11n2n MT4a5n18c MU4a2n2n12n3n3a \
NI4a20n NL4a10n NO4n6n1n OM3n16c PK4a16c PL8n16n PS4a21c PT4n4n11n2n QA4a21c RO4a16c RS3n13n2n \
RU9n5n15c SA2n18c SC4a2n2n16n3a SD2n12n SE3n16n1n SI5n8n2n SK4n6n10n SM1a5n5n12c SO4n3n12n \
ST4n4n11n2n SV4a20n TL3n14n2n TN2n3n13n2n TR5n1n16c UA6n19c VA3n15n VG4a16n XK4n10n2n YE4a4n18c";

/// The shortest IBAN in the registry.
pub(crate) const SHORTEST_IBAN: usize = 15;

/// The structures by their countries, for 26 times 26 codes.
static STRUCTURES: LazyLock<Vec<Option<&str>>> = LazyLock::new(|| {
    let mut structures = vec![None; 26 * 26];
    for entry in IBANS.split(' ') {
        if let Some(place) = place(entry.as_bytes()) {
            structures[place] = Some(&entry[2..]);
        }
    }
    structures
});

fn place(country: &[u8]) -> Option<usize> {
    let letter = |at: usize| country.get(at).filter(|byte| byte.is_ascii_uppercase());
    Some(usize::from(letter(0)? - b'A') * 26 + usize::from(letter(1)? - b'A'))
}

fn structure(country: &[u8]) -> Option<&'static str> {
    STRUCTURES[place(country)?]
}

fn parts(structure: &'static str) -> impl Iterator<Item = (usize, u8)> {
    structure
        .split_inclusive(|character: char| character.is_ascii_alphabetic())
        .filter_map(|part| {
            let (length, class) = part.split_at(part.len() - 1);
            Some((length.parse().ok()?, class.as_bytes()[0]))
        })
}

/// The length of an IBAN of the country with this code of two letters.
pub(crate) fn iban_length(country: &[u8]) -> Option<usize> {
    structure(country)
        .map(|structure| 4 + parts(structure).map(|(length, _)| length).sum::<usize>())
}

pub(crate) fn is_iban(value: &[u8]) -> bool {
    if value.len() < SHORTEST_IBAN || iban_length(&value[..2]) != Some(value.len()) {
        return false;
    }
    let mut rest = &value[4..];
    for (length, class) in structure(&value[..2]).into_iter().flat_map(parts) {
        let (part, after) = rest.split_at(length);
        rest = after;
        let fits = part.iter().all(|byte| match class {
            b'n' => byte.is_ascii_digit(),
            b'a' => byte.is_ascii_uppercase(),
            _ => byte.is_ascii_digit() || byte.is_ascii_uppercase(),
        });
        if !fits {
            return false;
        }
    }
    if !value[2..4].iter().all(u8::is_ascii_digit) || value[4..].iter().all(|byte| *byte == b'0') {
        return false;
    }
    let remainder = value[4..]
        .iter()
        .chain(&value[..4])
        .fold(0_u32, |rest, byte| {
            if byte.is_ascii_digit() {
                (rest * 10 + u32::from(byte - b'0')) % 97
            } else {
                (rest * 100 + u32::from(byte - b'A') + 10) % 97
            }
        });
    remainder == 1
}

fn digit(byte: u8) -> u32 {
    u32::from(byte.wrapping_sub(b'0'))
}

fn number(digits: &[u8]) -> u64 {
    digits
        .iter()
        .fold(0, |sum, byte| sum * 10 + u64::from(digit(*byte)))
}

fn pair(digits: &[u8], at: usize) -> u32 {
    digit(digits[at]) * 10 + digit(digits[at + 1])
}

fn all_digits(value: &[u8]) -> bool {
    value.iter().all(u8::is_ascii_digit)
}

/// Whether one digit fills the whole number, which passes several checks.
fn is_filler(digits: &[u8]) -> bool {
    digits.iter().all(|byte| *byte == digits[0])
}

fn weighted(digits: &[u8], weights: &[u32]) -> u32 {
    digits
        .iter()
        .zip(weights)
        .map(|(byte, weight)| digit(*byte) * weight)
        .sum()
}

fn is_leap(year: u32) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

/// Without a century a leap day is possible in every fourth year.
fn is_date(year: Option<u32>, year_in_century: u32, month: u32, day: u32) -> bool {
    let leap = year.map_or(year_in_century.is_multiple_of(4), is_leap);
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return false,
    };
    (1..=days).contains(&day)
}

fn luhn(digits: &[u8]) -> bool {
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(at, byte)| match (at % 2, digit(*byte)) {
            (0, value) => value,
            (_, value) => value * 2 / 10 + value * 2 % 10,
        })
        .sum();
    sum.is_multiple_of(10)
}

/// A card has the first digits of a known scheme, the length that it uses and
/// a Luhn digit.
fn is_card(value: &[u8]) -> bool {
    if !(13..=19).contains(&value.len()) || !all_digits(value) || is_filler(value) {
        return false;
    }
    let first = |count: usize| number(&value[..count]);
    let length = value.len();
    let scheme = match first(4) {
        4000..=4999 => matches!(length, 13 | 16 | 19),
        5100..=5599 | 2221..=2720 => length == 16,
        3400..=3499 | 3700..=3799 => length == 15,
        3000..=3059 | 3095 | 3600..=3699 | 3800..=3999 => (14..=19).contains(&length),
        2200..=2204 | 3528..=3589 | 6011 | 6200..=6299 | 6440..=6599 | 8100..=8171 => {
            (16..=19).contains(&length)
        }
        5018 | 5020 | 5038 | 5893 | 6304 | 6759 | 6761..=6763 => (13..=19).contains(&length),
        _ => false,
    };
    scheme && luhn(value)
}

/// 9 to 2 times the first eight digits minus the ninth is divisible by 11.
fn is_bsn(value: &[u8]) -> bool {
    let padded: Vec<u8>;
    let value = if value.len() == 8 {
        padded = [b"0", value].concat();
        &padded
    } else {
        value
    };
    if value.len() != 9 || !all_digits(value) || is_filler(value) || value.starts_with(b"00") {
        return false;
    }
    weighted(value, &[9, 8, 7, 6, 5, 4, 3, 2]) % 11 == digit(value[8])
}

/// Only the numbers of persons: those of companies start with another digit.
fn is_nif(value: &[u8]) -> bool {
    if value.len() != 9 || !all_digits(value) || is_filler(value) {
        return false;
    }
    let person = matches!(value[0], b'1' | b'2' | b'3') || value.starts_with(b"45");
    let rest = weighted(value, &[9, 8, 7, 6, 5, 4, 3, 2]) % 11;
    let expected = if rest < 2 { 0 } else { 11 - rest };
    person && digit(value[8]) == expected
}

/// Nobody is born after 2040 yet, so a later year is one of the last century.
const YOUNGEST: u32 = 40;

/// Month or day can be zero when they are not known or when the numbers of a
/// day ran out. 20 or 40 is added to the month for people who do not live there.
fn is_nrn(value: &[u8]) -> bool {
    if value.len() != 11 || !all_digits(value) || value[6..9] == *b"000" {
        return false;
    }
    let (year, month, day) = (pair(value, 0), pair(value, 2), pair(value, 4));
    let month = match month {
        20..=32 => month - 20,
        40..=52 => month - 40,
        _ => month,
    };
    let known = is_date(None, year, month, day);
    let unknown = month <= 12 && day <= 31 && (month == 0 || day == 0);
    if !known && !unknown {
        return false;
    }
    let check = number(&value[9..]);
    let base = number(&value[..9]);
    let is_born_after_2000 = year <= YOUNGEST && 97 - (2_000_000_000 + base) % 97 == check;
    97 - base % 97 == check || is_born_after_2000
}

/// ISO 7064 mod 11,10, and among the first ten digits exactly one occurs two or
/// three times.
fn is_idnr(value: &[u8]) -> bool {
    if value.len() != 11 || !all_digits(value) || value[0] == b'0' {
        return false;
    }
    let mut counts = [0_u8; 10];
    for byte in &value[..10] {
        counts[digit(*byte) as usize] += 1;
    }
    let repeated: Vec<u8> = counts.iter().copied().filter(|count| *count > 1).collect();
    if !matches!(repeated[..], [2 | 3]) {
        return false;
    }
    let product = value[..10].iter().fold(10, |product, byte| {
        let sum = (product + digit(*byte)) % 10;
        (if sum == 0 { 10 } else { sum }) * 2 % 11
    });
    (11 - product) % 10 == digit(value[10])
}

/// Sex, year, month, department, commune and order, with or without the key of
/// two digits. Corsica counts as 19 and 18.
fn is_nir(value: &[u8]) -> bool {
    if !matches!(value.len(), 13 | 15) {
        return false;
    }
    let mut digits = value[..13].to_vec();
    match value[5..7] {
        [b'2', b'A'] => digits[5..7].copy_from_slice(b"19"),
        [b'2', b'B'] => digits[5..7].copy_from_slice(b"18"),
        _ => {}
    }
    if !all_digits(&digits) || !all_digits(&value[13..]) {
        return false;
    }
    let sex = matches!(value[0], b'1' | b'2' | b'3' | b'4' | b'7' | b'8');
    let month = matches!(pair(&digits, 3), 1..=12 | 20 | 30..=42 | 50..=99);
    let place = pair(&digits, 5) > 0 && digits[7..10] != *b"000" && digits[10..13] != *b"000";
    let key = value.len() == 13 || 97 - number(&digits) % 97 == number(&value[13..]);
    sex && month && place && key
}

/// Digits can be replaced by letters, for people whose codes would be the same.
fn is_codice_fiscale(value: &[u8]) -> bool {
    const ODD: [u32; 26] = [
        1, 0, 5, 7, 9, 13, 15, 17, 19, 21, 2, 4, 18, 20, 11, 3, 6, 8, 12, 14, 16, 10, 22, 25, 24,
        23,
    ];
    if value.len() != 16 {
        return false;
    }
    let replaced = |byte: u8| match byte {
        b'0'..=b'9' => Some(digit(byte)),
        b'L'..=b'N' => Some(u32::from(byte - b'L')),
        b'P'..=b'V' => Some(u32::from(byte - b'P') + 3),
        _ => None,
    };
    let two = |at: usize| Some(replaced(value[at])? * 10 + replaced(value[at + 1])?);
    let letters = [0, 1, 2, 3, 4, 5, 11, 15]
        .iter()
        .all(|at| value[*at].is_ascii_uppercase());
    let Some(month) = b"ABCDEHLMPRST".iter().position(|month| *month == value[8]) else {
        return false;
    };
    let (Some(year), Some(day)) = (two(6), two(9)) else {
        return false;
    };
    let day = if day > 40 { day - 40 } else { day };
    let place = value[12..15].iter().all(|byte| replaced(*byte).is_some());
    let index = |byte: u8| {
        if byte.is_ascii_digit() {
            digit(byte)
        } else {
            u32::from(byte - b'A')
        }
    };
    if !letters || !place || !is_date(None, year, u32::try_from(month).unwrap_or(0) + 1, day) {
        return false;
    }
    let sum: u32 = value[..15]
        .iter()
        .enumerate()
        .map(|(at, byte)| match at % 2 {
            0 => ODD[index(*byte) as usize],
            _ => index(*byte),
        })
        .sum();
    sum % 26 == u32::from(value[15] - b'A')
}

/// Eight digits, or a letter and seven digits, and the letter that belongs to
/// their remainder by 23.
fn is_dni(value: &[u8]) -> bool {
    if value.len() != 9 || !all_digits(&value[1..8]) || is_filler(&value[1..8]) {
        return false;
    }
    let first = match value[0] {
        b'0'..=b'9' => u64::from(digit(value[0])),
        b'X' | b'K' | b'L' | b'M' => 0,
        b'Y' => 1,
        b'Z' => 2,
        _ => return false,
    };
    let rest = (first * 10_000_000 + number(&value[1..8])) % 23;
    usize::try_from(rest).is_ok_and(|rest| b"TRWAGMYFPDXBNJZSQVHLCKE"[rest] == value[8])
}

/// The number of the citizen card: eight digits, a digit, two letters or digits
/// and a digit.
fn is_cartao(value: &[u8]) -> bool {
    if value.len() != 12
        || !all_digits(&value[..9])
        || !value[9..11].iter().all(u8::is_ascii_uppercase)
        || !value[11].is_ascii_digit()
    {
        return false;
    }
    let sum: u32 = value
        .iter()
        .enumerate()
        .map(|(at, byte)| {
            let plain = if byte.is_ascii_digit() {
                digit(*byte)
            } else {
                u32::from(byte - b'A') + 10
            };
            match (at % 2, plain * 2) {
                (1, _) => plain,
                (_, twice) if twice > 9 => twice - 9,
                (_, twice) => twice,
            }
        })
        .sum();
    sum.is_multiple_of(10)
}

/// The century is in the month.
fn is_pesel(value: &[u8]) -> bool {
    if value.len() != 11 || !all_digits(value) {
        return false;
    }
    let (year, month, day) = (pair(value, 0), pair(value, 2), pair(value, 4));
    let century = [1900, 2000, 2100, 2200, 1800][(month / 20) as usize];
    if !is_date(Some(century + year), year, month % 20, day) {
        return false;
    }
    let sum = weighted(value, &[1, 3, 7, 9, 1, 3, 7, 9, 1, 3]);
    (10 - sum % 10) % 10 == digit(value[10])
}

/// Ten digits, or twelve with the century. 60 is added to the day for people who
/// are not registered as living there.
fn is_personnummer(value: &[u8]) -> bool {
    if !matches!(value.len(), 10 | 12) || !all_digits(value) {
        return false;
    }
    let short = &value[value.len() - 10..];
    let century = (value.len() == 12).then(|| pair(value, 0));
    if century.is_some_and(|century| !(18..=20).contains(&century)) {
        return false;
    }
    let (year, month, day) = (pair(short, 0), pair(short, 2), pair(short, 4));
    let day = if day > 60 { day - 60 } else { day };
    let full = century.map(|century| century * 100 + year);
    is_date(full, year, month, day) && short[6..9] != *b"000" && luhn(short)
}

/// Only the date can be checked: the check digit does not hold since 2007.
fn is_cpr(value: &[u8]) -> bool {
    value.len() == 10
        && all_digits(value)
        && is_date(None, pair(value, 4), pair(value, 2), pair(value, 0))
        && value[6..] != *b"0000"
}

/// The seventh character says the century.
fn is_hetu(value: &[u8]) -> bool {
    if value.len() != 11 || !all_digits(&value[..6]) || !all_digits(&value[7..10]) {
        return false;
    }
    let century = match value[6] {
        b'+' => 1800,
        b'-' | b'U'..=b'Y' => 1900,
        b'A'..=b'F' => 2000,
        _ => return false,
    };
    let (day, month, year) = (pair(value, 0), pair(value, 2), pair(value, 4));
    if !is_date(Some(century + year), year, month, day) || number(&value[7..10]) < 2 {
        return false;
    }
    let rest = (number(&value[..6]) * 1000 + number(&value[7..10])) % 31;
    usize::try_from(rest).is_ok_and(|rest| b"0123456789ABCDEFHJKLMNPRSTUVWXY"[rest] == value[10])
}

/// Seven digits, a check letter, and since 2013 a second letter that counts.
fn is_pps(value: &[u8]) -> bool {
    if !matches!(value.len(), 8 | 9) || !all_digits(&value[..7]) || is_filler(&value[..7]) {
        return false;
    }
    let second = match value.get(8) {
        None | Some(b'W' | b'T' | b'X') => 0,
        Some(letter @ (b'A' | b'B' | b'H')) => u32::from(letter - b'A') + 1,
        _ => return false,
    };
    let rest = (weighted(value, &[8, 7, 6, 5, 4, 3, 2]) + second * 9) % 23;
    b"WABCDEFGHIJKLMNOPQRSTUV"[rest as usize] == value[7]
}

/// The month can go up to 15 when the numbers of a day ran out.
fn is_svnr(value: &[u8]) -> bool {
    if value.len() != 10 || !all_digits(value) || value[0] == b'0' {
        return false;
    }
    let (day, month, year) = (pair(value, 4), pair(value, 6), pair(value, 8));
    let dated =
        is_date(None, year, month, day) || (13..=15).contains(&month) && (1..=31).contains(&day);
    dated && weighted(value, &[3, 7, 9, 0, 5, 8, 4, 2, 1, 6]) % 11 == digit(value[3])
}

/// 50 is added to the month for women, and 20 when the numbers of a day ran
/// out. Nine digits, given until 1953, have no check.
fn is_rodne_cislo(value: &[u8]) -> bool {
    if !matches!(value.len(), 9 | 10) || !all_digits(value) || is_filler(value) {
        return false;
    }
    let (year, month, day) = (pair(value, 0), pair(value, 2) % 50 % 20, pair(value, 4));
    let full = match (value.len(), year) {
        (9, 0..=53) => 1900 + year,
        (9, _) => 1800 + year,
        (_, 0..=53) => 2000 + year,
        (_, _) => 1900 + year,
    };
    if pair(value, 2) > 82 || !is_date(Some(full), year, month, day) {
        return false;
    }
    match value.len() {
        9 => (year <= 53 || year >= 80) && value[6..] != *b"000",
        _ => number(&value[..9]) % 11 % 10 == u64::from(digit(value[9])),
    }
}

/// Whether the value passes every check of its kind that can be done without
/// asking anybody.
pub(crate) fn passes(kind: Kind, value: &[u8]) -> bool {
    match kind {
        Kind::Iban => is_iban(value),
        Kind::Card => is_card(value),
        Kind::AtSvnr => is_svnr(value),
        Kind::BeNrn => is_nrn(value),
        Kind::CzRc => is_rodne_cislo(value),
        Kind::DeIdnr => is_idnr(value),
        Kind::DkCpr => is_cpr(value),
        Kind::EsDni => is_dni(value),
        Kind::FiHetu => is_hetu(value),
        Kind::FrNir => is_nir(value),
        Kind::IePps => is_pps(value),
        Kind::ItCf => is_codice_fiscale(value),
        Kind::NlBsn => is_bsn(value),
        Kind::PlPesel => is_pesel(value),
        Kind::PtCc => is_cartao(value),
        Kind::PtNif => is_nif(value),
        Kind::SePnr => is_personnummer(value),
        Kind::Email | Kind::Phone => false,
    }
}

#[cfg(test)]
mod tests;
