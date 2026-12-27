//! The words that say what a value is: the name of a column, a key or the text
//! in front of it.

use crate::kind::{Kind, Kinds};

/// How far before a value its label is looked for.
const REACH: usize = 72;
/// Words between a label and its value that are skipped.
const MOST_SKIPPED: usize = 3;
const MOST_WORDS: usize = 8;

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
            "cell",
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
        &[
            "rodnecislo",
            "rodcislo",
            "rc",
            "birthnumber",
            "rodnec",
            "rcislo",
        ],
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
            "nationalnumber",
            "nationalidentifier",
            "nationalidentitynumber",
            "identitynumber",
            "identificationnumber",
            "socialsecurity",
            "socialsecuritynumber",
            "socialsecurityno",
            "personalid",
            "personalcode",
            "taxid",
            "taxnumber",
            "taxidnumber",
            "tin",
            "nin",
            "nino",
            "citizenid",
            "idnumber",
            "idcode",
            "personid",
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

/// The label in front of the value that starts at `at`.
pub(crate) fn before(text: &[u8], at: usize) -> Label {
    let words = Words::before(text, at);
    let words = words.all();
    let mut skipped = 0;
    let (mut met_other, mut names_somebody) = (false, false);
    for from in 0..words.len() {
        if skipped > MOST_SKIPPED {
            break;
        }
        let found = joined(&words[from..]);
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
            if found == Kinds::only(Kind::Email) && NEUTRAL.contains(&words[from].as_str()) {
                names_somebody = true;
            } else if !found.is_empty() {
                return Label::Is(found);
            }
        }
        let word = words[from].as_str();
        if OTHER.contains(&word) {
            if from == 0 && word != "id" {
                return Label::Other;
            }
            met_other = true;
        }
        if !NEUTRAL.contains(&word) {
            skipped += 1;
        }
    }
    match (met_other, names_somebody) {
        (true, _) => Label::Other,
        (_, true) => Label::Is(Kinds::only(Kind::Email)),
        _ => Label::None,
    }
}

/// The kinds whose label is made of the nearest one to four words.
fn joined(words: &[String]) -> Kinds {
    for count in (1..=words.len().min(4)).rev() {
        let mut all = String::new();
        for word in words[..count].iter().rev() {
            all.push_str(word);
        }
        let found = LABELS
            .iter()
            .filter(|(_, labels)| labels.contains(&all.as_str()))
            .fold(Kinds::NONE, |found, (kinds, _)| found.or(*kinds));
        if !found.is_empty() {
            return found;
        }
    }
    Kinds::NONE
}

/// The words before a value, the nearest first, up to what ends a field.
struct Words(Vec<String>);

impl Words {
    fn all(&self) -> &[String] {
        &self.0
    }

    fn before(text: &[u8], at: usize) -> Self {
        let start = at.saturating_sub(REACH);
        let near = &text[start..at];
        let near = &near[field_start(near)..];
        let mut words: Vec<String> = Vec::new();
        let mut word = String::new();
        let mut was_lower = false;
        let decoded = String::from_utf8_lossy(near);
        for character in decoded.chars() {
            let folded = fold(character);
            if folded.is_empty() {
                push(&mut words, &mut word);
                was_lower = false;
                continue;
            }
            if character.is_uppercase() && was_lower {
                push(&mut words, &mut word);
            }
            was_lower = character.is_lowercase();
            word.push_str(folded.as_str());
        }
        push(&mut words, &mut word);
        if start > 0 && near.len() == at - start && !words.is_empty() {
            // The first word can be the end of a longer one.
            words.remove(0);
        }
        words.reverse();
        words.truncate(MOST_WORDS);
        Self(words)
    }
}

fn push(words: &mut Vec<String>, word: &mut String) {
    if !word.is_empty() {
        words.push(std::mem::take(word));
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

/// A letter without its accent in lower case, or nothing.
fn fold(character: char) -> String {
    let plain = match character {
        'a'..='z' => return character.to_string(),
        'A'..='Z' => return character.to_ascii_lowercase().to_string(),
        _ => character.to_lowercase().next().unwrap_or(character),
    };
    let plain = match plain {
        '\u{e0}'..='\u{e5}' | '\u{101}' | '\u{105}' => "a",
        '\u{e6}' => "ae",
        '\u{e7}' | '\u{107}' | '\u{10d}' => "c",
        '\u{10f}' | '\u{111}' => "d",
        '\u{e8}'..='\u{eb}' | '\u{119}' | '\u{11b}' => "e",
        '\u{ec}'..='\u{ef}' => "i",
        '\u{142}' => "l",
        '\u{f1}' | '\u{144}' | '\u{148}' => "n",
        '\u{f2}'..='\u{f6}' | '\u{f8}' => "o",
        '\u{159}' => "r",
        '\u{15b}' | '\u{161}' => "s",
        '\u{165}' => "t",
        '\u{f9}'..='\u{fc}' | '\u{16f}' => "u",
        '\u{fd}' | '\u{ff}' => "y",
        '\u{17a}' | '\u{17c}' | '\u{17e}' => "z",
        '\u{df}' => "ss",
        _ => "",
    };
    plain.to_owned()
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
        assert!(says("ssn=", Kind::SePnr) && says("tax_id: ", Kind::DeIdnr));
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
    fn half_a_word_at_the_edge_is_no_label() {
        let text = format!("{}bsn {}", "x".repeat(40), "y ".repeat(35));
        assert_eq!(before(text.as_bytes(), text.len()), Label::None);
    }
}
