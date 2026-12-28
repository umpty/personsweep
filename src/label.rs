//! The words that say what a value is: the name of a column, a key or the text
//! in front of it.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::kind::{Kind, Kinds};

/// How far before a value its label is looked for.
pub(crate) const REACH: usize = 72;
/// Words between a label and its value that are skipped.
const MOST_SKIPPED: usize = 3;
const MOST_WORDS: usize = 8;
/// The longest key with its parameters.
const LONGEST_KEY: usize = 128;

/// Labels without spaces, capitals and accents.
const LABELS: &[(Kinds, &[&str])] = &[
    (
        Kinds::only(Kind::Email),
        &[
            "email",
            "emails",
            "mail",
            "mailto",
            "emailaddress",
            "mailaddress",
            "emailadres",
            "mailadres",
            "epost",
            "correo",
            "courriel",
            "emailadresse",
            "mailadresse",
            "login",
            "username",
            "user",
            "gebruiker",
            "recipient",
            "sender",
            "rcpt",
            "rcptto",
            "mailfrom",
            "replyto",
            "upn",
            "customer",
            "klant",
            "kunde",
            "client",
            "account",
            "contactemail",
            "sahkoposti",
            "adreselektroniczny",
            "from",
            "to",
            "cc",
            "bcc",
        ],
    ),
    (
        Kinds::only(Kind::Phone),
        &[
            "phone",
            "phones",
            "telephone",
            "telefoon",
            "telefoonnummer",
            "telefoonnr",
            "telefon",
            "telefonnummer",
            "telefono",
            "telefone",
            "tel",
            "mobile",
            "mobiel",
            "mobil",
            "mobilnummer",
            "mobiltelefon",
            "cellphone",
            "gsm",
            "msisdn",
            "handy",
            "handynummer",
            "portable",
            "movil",
            "telemovel",
            "cellulare",
            "puhelin",
            "puhelinnumero",
            "komorka",
            "whatsapp",
            "phonenumber",
            "phoneno",
            "mobilenumber",
        ],
    ),
    (
        Kinds::only(Kind::Iban),
        &[
            "iban",
            "bankaccount",
            "bankrekening",
            "rekeningnummer",
            "kontonummer",
            "accountnumber",
        ],
    ),
    (
        Kinds::only(Kind::Card),
        &[
            "card",
            "cardnumber",
            "cardno",
            "cardnr",
            "creditcard",
            "creditcardnumber",
            "debitcard",
            "ccnumber",
            "ccnum",
            "ccno",
            "cc",
            "pan",
            "kaartnummer",
            "creditkaart",
            "kreditkarte",
            "kartennummer",
            "kreditkartennummer",
            "cartebancaire",
            "numerocarte",
            "tarjeta",
            "numerotarjeta",
            "cartadicredito",
            "cartao",
            "kortnummer",
            "kortnumero",
            "visa",
            "mastercard",
            "amex",
            "maestro",
        ],
    ),
    (
        Kinds::only(Kind::AtSvnr),
        &[
            "svnr",
            "svnummer",
            "sozialversicherungsnummer",
            "versicherungsnummer",
            "vsnr",
            "ecard",
            "atsvnr",
        ],
    ),
    (
        Kinds::only(Kind::BeNrn),
        &[
            "rijksregisternummer",
            "rijksregister",
            "rrn",
            "insz",
            "inss",
            "niss",
            "nrn",
            "nn",
            "registrenational",
            "numeroregistrenational",
            "numeronational",
            "numerodunregistrenational",
            "nationaalnummer",
            "nationalregisternummer",
            "rijksregisternr",
            "bisnummer",
            "numerobis",
        ],
    ),
    (
        Kinds::only(Kind::CzRc),
        &["rodnecislo", "rodcislo", "birthnumber", "rodnec", "rcislo"],
    ),
    (
        Kinds::only(Kind::DeIdnr),
        &[
            "steuerid",
            "steueridnr",
            "steueridentifikationsnummer",
            "steuerlicheidentifikationsnummer",
            "idnr",
            "identifikationsnummer",
            "steueridentnummer",
            "tin",
            "tinde",
        ],
    ),
    (
        Kinds::only(Kind::DkCpr),
        &[
            "cpr",
            "cprnr",
            "cprnummer",
            "cprno",
            "cprnumber",
            "personnr",
        ],
    ),
    (
        Kinds::only(Kind::EsDni),
        &[
            "dni",
            "nie",
            "nif",
            "dninie",
            "niedni",
            "nifnie",
            "documentoidentidad",
            "documentonacional",
        ],
    ),
    (
        Kinds::only(Kind::FiHetu),
        &[
            "hetu",
            "henkilotunnus",
            "henkilotunnukset",
            "sotu",
            "personbeteckning",
        ],
    ),
    (
        Kinds::only(Kind::FrNir),
        &[
            "nir",
            "nss",
            "securitesociale",
            "numerosecuritesociale",
            "numerodesecuritesociale",
            "secu",
            "numsecu",
            "nosecu",
            "numerosecu",
            "insee",
            "numeroinsee",
            "cartevitale",
            "inseenumber",
        ],
    ),
    (
        Kinds::only(Kind::IePps),
        &["pps", "ppsn", "ppsno", "ppsnumber"],
    ),
    (
        Kinds::only(Kind::ItCf),
        &["codicefiscale", "codfiscale", "codfisc", "cf", "fiscalcode"],
    ),
    (
        Kinds::only(Kind::NlBsn),
        &[
            "bsn",
            "bsnnummer",
            "bsnnr",
            "burgerservicenummer",
            "burgerservicenr",
            "sofinummer",
            "sofinr",
            "sofi",
            "citizenservicenumber",
            "burgernummer",
        ],
    ),
    (
        Kinds::only(Kind::PlPesel),
        &["pesel", "nrpesel", "numerpesel", "peselnumber"],
    ),
    (
        Kinds::only(Kind::PtCc),
        &[
            "cartaocidadao",
            "cartaodecidadao",
            "numerocc",
            "bi",
            "bilheteidentidade",
        ],
    ),
    (
        Kinds::only(Kind::PtNif),
        &[
            "nif",
            "contribuinte",
            "numerocontribuinte",
            "numerodecontribuinte",
            "nifpt",
            "numerofiscal",
        ],
    ),
    (
        Kinds::only(Kind::SePnr),
        &[
            "personnummer",
            "persnr",
            "pnr",
            "personnr",
            "samordningsnummer",
            "personalidentitynumber",
            "personalnumber",
        ],
    ),
    (
        Kinds::NATIONAL,
        &[
            "ssn",
            "nationalid",
            "nationalidnumber",
            "nationalidentifier",
            "nationalidentitynumber",
            "identitynumber",
            "identificationnumber",
            "socialsecurity",
            "socialsecuritynumber",
            "socialsecurityno",
            "personalcode",
            "taxnumber",
            "taxidnumber",
            "tin",
            "nin",
            "nino",
            "citizenid",
            "idnumber",
            "idcode",
            "personalidentificationnumber",
            "insurancenumber",
            "governmentid",
            "govid",
        ],
    ),
];

/// Words that belong to a label without a meaning of their own.
const NEUTRAL: &[&str] = &[
    "number", "num", "nummer", "nr", "no", "numero", "numer", "value", "waarde", "wert", "valeur",
    "is", "was", "are", "the", "het", "de", "der", "die", "das", "van", "of", "for", "voor", "fur",
    "raw", "new", "old", "input", "string", "text", "field", "plain", "primary", "main", "home",
    "work", "private", "prive", "customer", "klant", "user", "patient", "employee", "member",
    "person", "persoon", "client", "contact", "current", "previous", "n",
];

/// A label with one of these behind it is about something else: `phone_id`.
const OTHER: &[&str] = &[
    "id",
    "ids",
    "count",
    "counter",
    "type",
    "hash",
    "hashed",
    "len",
    "length",
    "size",
    "order",
    "orders",
    "ordernumber",
    "invoice",
    "factuur",
    "rechnung",
    "facture",
    "ref",
    "reference",
    "timestamp",
    "time",
    "date",
    "port",
    "pid",
    "version",
    "build",
    "offset",
    "amount",
    "total",
    "price",
    "bytes",
    "status",
    "session",
    "transaction",
    "ticket",
    "batch",
    "serial",
    "sku",
    "ean",
    "barcode",
    "rsin",
    "kvk",
    "siren",
    "siret",
    "duration",
    "uptime",
    "epoch",
    "seq",
    "sequence",
    "queue",
    "job",
    "task",
    "line",
    "row",
    "tracking",
    "isbn",
    "imei",
];

/// What a piece of text says about the value that follows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Label {
    /// Nothing that is known.
    None,
    Is(Kinds),
    /// It is certainly something else, such as the number of an order.
    Other,
}

impl Label {
    pub(crate) fn says(self, kind: Kind) -> bool {
        matches!(self, Self::Is(kinds) if kinds.has(kind))
    }

    pub(crate) fn or(self, other: Self) -> Self {
        if self == Self::None { other } else { self }
    }
}

/// The label in the name of a column, a key or a field.
pub(crate) fn of_name(name: &[u8]) -> Label {
    before(name, name.len())
}

/// The label right behind a value, as in `123 (BSN)`.
pub(crate) fn after(text: &[u8], end: usize) -> Label {
    let rest = &text[end..text.len().min(end + 32)];
    let Some(start) = rest.iter().position(|byte| !b" (:=-\t".contains(byte)) else {
        return Label::None;
    };
    if start == 0 || !rest[..start].contains(&b'(') {
        return Label::None;
    }
    let stop = rest[start..].iter().position(|byte| *byte == b')');
    stop.map_or(Label::None, |stop| of_name(&rest[start..start + stop]))
}

/// What a word, or a few of them together, can mean.
#[derive(Debug, Clone, Copy, Default)]
struct Meaning {
    kinds: Kinds,
    is_neutral: bool,
    is_other: bool,
}

static MEANINGS: LazyLock<HashMap<&[u8], Meaning>> = LazyLock::new(|| {
    let mut meanings: HashMap<&[u8], Meaning> = HashMap::new();
    for (kinds, labels) in LABELS {
        for label in *labels {
            let known = meanings.entry(label.as_bytes()).or_default();
            known.kinds = known.kinds.or(*kinds);
        }
    }
    for word in NEUTRAL {
        meanings.entry(word.as_bytes()).or_default().is_neutral = true;
    }
    for word in OTHER {
        meanings.entry(word.as_bytes()).or_default().is_other = true;
    }
    meanings
});

/// The label in front of the value that starts at `at`.
pub(crate) fn before(text: &[u8], at: usize) -> Label {
    if text[..at].ends_with(b":")
        && let label @ Label::Is(_) = before_parameters(text, at)
    {
        return label;
    }
    let words = Words::before(text, at);
    let mut skipped = 0;
    let (mut met_other, mut names_somebody) = (false, false);
    let mut after_key = false;
    for from in 0..words.count {
        if skipped > MOST_SKIPPED {
            break;
        }
        let word = MEANINGS
            .get(words.joined(from, 1))
            .copied()
            .unwrap_or_default();
        let found = words.meaning(from);
        // `bsn_id` names the key of a row, and not a number of a person.
        if !found.is_empty() && after_key {
            return Label::None;
        }
        if !found.is_empty() {
            let strict = Kinds::only(Kind::Phone).with(Kind::Card);
            let found = if skipped > 0 {
                found.without(strict)
            } else {
                found
            };
            if met_other {
                return Label::Other;
            }
            // `BSN of customer` is about the number, and `customer` alone is a name.
            if found == Kinds::only(Kind::Email) && word.is_neutral {
                names_somebody = true;
            } else if !found.is_empty() {
                return Label::Is(found);
            }
        }
        // `id` is how many tables name the key, and the key can be a number of a person.
        let is_key = matches!(words.joined(from, 1), b"id" | b"ids");
        after_key = is_key;
        if word.is_other && !is_key {
            if from == 0 {
                return Label::Other;
            }
            met_other = true;
        }
        if !word.is_neutral {
            skipped += 1;
        }
    }
    match (met_other, names_somebody) {
        (true, _) => Label::Other,
        (_, true) => Label::Is(Kinds::only(Kind::Email)),
        _ => Label::None,
    }
}

/// The label in `EMAIL;TYPE=INTERNET:`, as cards and calendars write it.
fn before_parameters(text: &[u8], at: usize) -> Label {
    let start = &text[..at.min(LONGEST_KEY)];
    let is_key =
        at <= LONGEST_KEY && start.iter().position(|byte| *byte == b':') == at.checked_sub(1);
    match start.iter().position(|byte| *byte == b';') {
        Some(end) if is_key => before(&start[..end], end),
        _ => Label::None,
    }
}

/// The words before a value without capitals and accents, up to what ends a
/// field. They stand behind each other, so that several are one piece as well.
struct Words {
    letters: [u8; 2 * REACH],
    /// Where the words start, the nearest first, with the end in front.
    starts: [usize; MOST_WORDS + 1],
    count: usize,
}

impl Words {
    fn before(text: &[u8], at: usize) -> Self {
        let start = at.saturating_sub(REACH);
        let near = &text[start..at];
        let near = &near[field_start(near)..];
        let mut letters = [0; 2 * REACH];
        let mut length = 0;
        // Where each word starts, the first one first.
        let mut starts = [0; REACH + 1];
        let mut count = 0;
        let (mut was_lower, mut is_inside) = (false, false);
        let (mut is_edge, mut is_cut) = (true, false);
        for chunk in near.utf8_chunks() {
            // Letters of an older encoding, of which most are in the same places.
            let older = chunk.invalid().iter().map(|byte| char::from(*byte));
            for character in chunk.valid().chars().chain(older) {
                let (folded, width) = fold(character);
                is_cut |= is_edge && width > 0;
                is_edge = false;
                if width == 0 {
                    (was_lower, is_inside) = (false, false);
                    continue;
                }
                if !is_inside || character.is_uppercase() && was_lower {
                    starts[count] = length;
                    count += 1;
                }
                is_inside = true;
                was_lower = character.is_lowercase();
                letters[length..length + width].copy_from_slice(&folded[..width]);
                length += width;
            }
        }
        // The first word can be the end of a longer one.
        let first = usize::from(start > 0 && near.len() == at - start && is_cut);
        let mut words = Self {
            letters,
            starts: [length; MOST_WORDS + 1],
            count: (count - first).min(MOST_WORDS),
        };
        for (at, start) in starts[first..count]
            .iter()
            .rev()
            .take(MOST_WORDS)
            .enumerate()
        {
            words.starts[at + 1] = *start;
        }
        words
    }

    /// So many words as one, of which the last is this one.
    fn joined(&self, last: usize, count: usize) -> &[u8] {
        &self.letters[self.starts[last + count]..self.starts[last]]
    }

    /// The kinds whose label is made of up to four words that end here.
    fn meaning(&self, last: usize) -> Kinds {
        (1..=(self.count - last).min(4))
            .rev()
            .filter_map(|count| MEANINGS.get(self.joined(last, count)))
            .map(|meaning| meaning.kinds)
            .find(|kinds| !kinds.is_empty())
            .unwrap_or_default()
    }
}

/// Where the field starts that the end of this text belongs to: behind the last
/// separator or the last long number.
fn field_start(text: &[u8]) -> usize {
    let mut digits = 0;
    for (at, byte) in text.iter().enumerate().rev() {
        if byte.is_ascii_digit() {
            digits += 1;
            if digits == 5 {
                return text[at..]
                    .iter()
                    .position(|byte| !byte.is_ascii_alphanumeric())
                    .map_or(text.len(), |length| at + length);
            }
        } else {
            digits = 0;
        }
        if b",;&|{}\n\r\t".contains(byte) {
            return at + 1;
        }
    }
    0
}

/// A letter without its accent in lower case, and how many bytes of the two are
/// used. None are for what is not a letter.
fn fold(character: char) -> ([u8; 2], usize) {
    let lower = character.to_lowercase().next().unwrap_or(character);
    let plain = match lower {
        'a'..='z' => return ([u8::try_from(lower).unwrap_or_default(), 0], 1),
        '\u{e6}' => return (*b"ae", 2),
        '\u{df}' => return (*b"ss", 2),
        '\u{e0}'..='\u{e5}' | '\u{101}' | '\u{105}' => b'a',
        '\u{e7}' | '\u{107}' | '\u{10d}' => b'c',
        '\u{10f}' | '\u{111}' => b'd',
        '\u{e8}'..='\u{eb}' | '\u{119}' | '\u{11b}' => b'e',
        '\u{ec}'..='\u{ef}' => b'i',
        '\u{142}' => b'l',
        '\u{f1}' | '\u{144}' | '\u{148}' => b'n',
        '\u{f2}'..='\u{f6}' | '\u{f8}' => b'o',
        '\u{159}' => b'r',
        '\u{15b}' | '\u{161}' => b's',
        '\u{165}' => b't',
        '\u{f9}'..='\u{fc}' | '\u{16f}' => b'u',
        '\u{fd}' | '\u{ff}' => b'y',
        '\u{17a}' | '\u{17c}' | '\u{17e}' => b'z',
        _ => return ([0; 2], 0),
    };
    ([plain, 0], 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(text: &str, kind: Kind) -> bool {
        before(text.as_bytes(), text.len()).says(kind)
    }

    #[test]
    fn finds_the_label_in_the_notations_of_keys() {
        for text in [
            "bsn=",
            "BSN: ",
            "\"bsn\": \"",
            "<bsn>",
            "userBsn=",
            "customer_bsn = '",
            "bsn-nummer: ",
            "BSN nr. ",
            "Burgerservicenummer: ",
            "burger_service_nummer=",
            "het BSN van klant ",
            "<field name=\"bsn\">",
            "a=1&bsn=",
            "{\\\"bsn\\\":\\\"",
            "bsn[]=",
        ] {
            assert!(says(text, Kind::NlBsn), "{text}");
        }
        assert!(says("rodn\u{e9} \u{10d}\u{ed}slo: ", Kind::CzRc));
        assert!(says(
            "Num\u{e9}ro de s\u{e9}curit\u{e9} sociale : ",
            Kind::FrNir
        ));
        assert!(says("ssn=", Kind::SePnr) && says("steuer_id: ", Kind::DeIdnr));
        assert!(says("e-mail: ", Kind::Email) && says("telefoonNr=", Kind::Phone));
    }

    #[test]
    fn a_label_belongs_to_the_nearest_value() {
        assert!(!says("bsn=123456782, order=", Kind::NlBsn));
        assert!(!says("bsn 123456782 order ", Kind::NlBsn));
        assert!(!says("{\"bsn\":null,\"order\":\"", Kind::NlBsn));
        assert!(!says("phone_id=", Kind::Phone) && !says("bsn_count: ", Kind::NlBsn));
        assert_eq!(of_name(b"order_id"), Label::Other);
        assert_eq!(of_name(b"kleur"), Label::None);
    }

    #[test]
    fn a_label_can_stand_behind_the_value() {
        assert!(after(b"123456782 (BSN)", 9).says(Kind::NlBsn));
        assert_eq!(after(b"123456782 BSN", 9), Label::None);
        assert_eq!(after(b"123456782", 9), Label::None);
    }

    #[test]
    fn a_key_can_have_parameters() {
        assert!(
            says("EMAIL;TYPE=INTERNET:", Kind::Email)
                && says("item1.TEL;TYPE=HOME;x=y:", Kind::Phone)
        );
        assert!(!says("EMAIL;TYPE=x: a, b:", Kind::Email) && !says("NOTE;TYPE=x:", Kind::Email));
    }

    #[test]
    fn half_a_word_at_the_edge_is_no_label() {
        let text = format!("{}bsn {}", "x".repeat(40), "y ".repeat(35));
        assert_eq!(before(text.as_bytes(), text.len()), Label::None);
        let text = format!("{} bsn: ", "\u{4f60}".repeat(60));
        assert!(says(&text, Kind::NlBsn));
    }
}
