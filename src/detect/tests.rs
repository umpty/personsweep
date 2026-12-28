use super::*;

struct Hits(Vec<Hit>);

impl Sink for Hits {
    fn hit(&mut self, hit: Hit) {
        self.0.push(hit);
    }
    fn counted(&mut self, _: Kinds, _: Kinds, _: &[u8], _: usize) {}
}

fn hits_in(text: &str, context: Context) -> Vec<(Kind, String, Strength)> {
    let mut hits = Hits(Vec::new());
    scan(text.as_bytes(), Kinds::all(), context, &mut hits);
    hits.0
        .into_iter()
        .map(|hit| (hit.kind, text[hit.start..hit.end].to_owned(), hit.strength))
        .collect()
}

/// What is sure in a text.
fn sure(text: &str) -> Vec<(Kind, String)> {
    hits_in(text, Context::TEXT)
        .into_iter()
        .filter(|hit| hit.2 == Strength::Sure)
        .map(|hit| (hit.0, hit.1))
        .collect()
}

fn one(kind: Kind, value: &str) -> Vec<(Kind, String)> {
    vec![(kind, value.to_owned())]
}

#[test]
fn an_iban_is_found_in_the_ways_it_is_written() {
    for value in [
        "NL73TEST0000000123",
        "nl73test0000000123",
        "NL73 TEST 0000 0001 23",
        "NL73-TEST-0000-0001-23",
        "NL73\u{a0}TEST\u{a0}0000\u{a0}0001\u{a0}23",
        "NL73TEST 0000000123",
    ] {
        assert_eq!(
            sure(&format!("paid to {value}, thanks")),
            one(Kind::Iban, value),
            "{value}"
        );
    }
    assert_eq!(
        sure(":25:NL73TEST0000000123EUR"),
        one(Kind::Iban, "NL73TEST0000000123")
    );
    assert_eq!(
        sure("NL74TEST0000000123 NL73TEST00000001234 NL73 TEST 0000"),
        []
    );
}

#[test]
fn a_card_in_groups_is_sure_and_a_bare_one_needs_a_label() {
    assert_eq!(
        sure("4000 0000 0000 0101 12/29"),
        one(Kind::Card, "4000 0000 0000 0101")
    );
    assert_eq!(
        sure("4000-0000-0000-0101"),
        one(Kind::Card, "4000-0000-0000-0101")
    );
    assert_eq!(
        sure("card=4000000000000101"),
        one(Kind::Card, "4000000000000101")
    );
    assert_eq!(sure("ref 4000000000000101"), []);
    // A table of numbers, not a card.
    assert_eq!(sure("1234 4000 0000 0000 0101 5678"), []);
}

#[test]
fn a_label_makes_a_number_sure() {
    for (text, kind, value) in [
        ("\"bsn\": \"999900055\"", Kind::NlBsn, "999900055"),
        ("bsn 9999.00.055", Kind::NlBsn, "9999.00.055"),
        ("BSN: 999 900 055", Kind::NlBsn, "999 900 055"),
        ("999900055 (BSN)", Kind::NlBsn, "999900055"),
        ("pesel=00010100015", Kind::PlPesel, "00010100015"),
        ("dni: 99000001C", Kind::EsDni, "99000001C"),
        ("cpr 010100-0123", Kind::DkCpr, "010100-0123"),
    ] {
        assert_eq!(sure(text), one(kind, value), "{text}");
    }
}

#[test]
fn a_number_without_a_label_is_only_possible() {
    for text in [
        "999900055",
        "order 999900055",
        "id=999900055",
        "010100-0123",
    ] {
        assert_eq!(sure(text), [], "{text}");
    }
    let possible = hits_in("999900055", Context::TEXT);
    assert_eq!(
        possible,
        [(Kind::NlBsn, "999900055".to_owned(), Strength::Possible)]
    );
    assert_eq!(hits_in("order 999900055", Context::TEXT), []);
}

#[test]
fn a_date_with_four_digits_is_not_sure() {
    // Passes for a Finnish, a Danish and a Swedish number.
    assert_eq!(sure("order 260501-0044 260501-0052"), []);
    assert_eq!(sure("cpr 010100-9160"), one(Kind::DkCpr, "010100-9160"));
    assert_eq!(
        sure("handled 010100-901H"),
        one(Kind::FiHetu, "010100-901H")
    );
}

#[test]
fn codes_that_pass_by_chance_are_not_sure() {
    assert_eq!(sure("session be74999000000012"), []);
    assert_eq!(sure("code 990000001ZZ4"), []);
    assert_eq!(
        sure("iban be74999000000012"),
        one(Kind::Iban, "be74999000000012")
    );
    assert_eq!(
        sure("paid to BE74999000000012"),
        one(Kind::Iban, "BE74999000000012")
    );
}

#[test]
fn drawings_and_decimals_are_no_numbers_of_people() {
    for text in [
        "c 1.5,7.6894977 c 2",
        "7.6894977C",
        "12.345,678 z",
        "4000 0000-0000 0101",
    ] {
        assert_eq!(sure(text), [], "{text}");
    }
}

#[test]
fn a_number_is_reported_as_one_thing() {
    for number in 9_999_000_000_u64..9_999_002_000 {
        assert!(hits_in(&number.to_string(), Context::TEXT).len() <= 1);
    }
    for number in 10_190_000_u64..10_192_000 {
        assert!(hits_in(&format!("ssn=0{number}00"), Context::TEXT).len() <= 1);
    }
}

#[test]
fn a_part_of_something_longer_is_nothing() {
    for text in [
        "999900055.25",
        "0.999900055",
        "2026-999900055-1",
        "a999900055",
        "999900055b",
        "999900055-a1",
        "3f2504e0-4f89-11d3-9a0c-999900055000",
        "3f2504e0-4f89-11d3-abcd-000000000ZZ4",
        "999900055@made-up-mail.eu",
    ] {
        let found = hits_in(text, Context::TEXT);
        assert!(
            found.iter().all(|hit| hit.0 == Kind::Email),
            "{text} {found:?}"
        );
    }
}

#[test]
fn separators_can_be_signs_that_look_alike() {
    for sign in ["\u{2011}", "\u{2013}", "&nbsp;", "%20", "\u{2009}", "_"] {
        let text = format!("bsn: 9999{sign}00{sign}055");
        assert_eq!(sure(&text).len(), 1, "{text}");
    }
}

#[test]
fn the_name_of_a_column_is_a_label() {
    let context = Context {
        label: label::of_name(b"customer_bsn"),
        is_cell: true,
        ..Context::TEXT
    };
    let found = hits_in("999900055", context);
    assert_eq!(
        found,
        [(Kind::NlBsn, "999900055".to_owned(), Strength::Sure)]
    );
}

#[test]
fn a_mail_address_is_sure_where_people_are_named() {
    let address = "ada.kestrel@made-up-mail.eu";
    for text in [
        format!("2026-05-01 10:00:00 login by {address}"),
        format!("email={address}"),
        format!("{{\"email\":\"{address}\"}}"),
        format!("To: Ada <{address}>"),
        format!("user {address}."),
    ] {
        assert_eq!(sure(&text), one(Kind::Email, address), "{text}");
    }
    let encoded = "GET /login?email=ada.kestrel%40made-up-mail.eu&x=1 10:00:00";
    assert_eq!(
        sure(encoded),
        one(Kind::Email, "ada.kestrel%40made-up-mail.eu")
    );
}

#[test]
fn a_mail_address_of_an_author_or_a_company_is_only_possible() {
    for text in [
        "10:00:00 mail to info@made-up-mail.eu",
        "Copyright 2026 Ada <ada@made-up-mail.eu>",
        "Signed-off-by: Ada <ada@made-up-mail.eu>",
        "author email: ada@made-up-mail.eu",
        "ada@made-up-mail.eu",
    ] {
        assert_eq!(sure(text), [], "{text}");
        assert_eq!(hits_in(text, Context::TEXT).len(), 1, "{text}");
    }
}

#[test]
fn what_only_looks_like_a_mail_address_is_nothing() {
    for text in [
        "icon@2x.png",
        "git@github.com:umpty/x.git",
        "react@18.2.0",
        "getty@tty1.service",
        "a@b",
        "@media",
        "x@.nl",
        "postgres://app:geheim@db.made-up-mail.eu/shop",
        "https://ada@made-up-mail.eu/x",
        "@",
        "%40",
        "@@@.nl",
    ] {
        assert_eq!(hits_in(text, Context::TEXT), [], "{text}");
    }
}

#[test]
fn a_phone_number_needs_a_country_or_a_label() {
    assert_eq!(
        sure("tel: 020 7946 0123"),
        one(Kind::Phone, "020 7946 0123")
    );
    assert_eq!(
        sure("mobile=+31 (0)97 0123 4567"),
        one(Kind::Phone, "+31 (0)97 0123 4567")
    );
    assert_eq!(
        sure("10:00:00 sms to +442079460123"),
        one(Kind::Phone, "+442079460123")
    );
    assert_eq!(
        sure("10:00:00 GET /?phone=%2B442079460123"),
        one(Kind::Phone, "%2B442079460123")
    );
    for text in [
        "10:00:00 +1234 rows",
        "020 7946 0123",
        "phone_id=2079460123",
        "mobile: 20260501",
        "cell 100000012",
        "+442079460123456789",
        "+00000000000",
    ] {
        assert_eq!(sure(text), [], "{text}");
    }
}

#[test]
fn examples_are_told_apart() {
    for text in [
        "4242 4242 4242 4242",
        "NL91ABNA0417164300",
        "bsn=123456782",
        "10:00:00 ada@example.org",
    ] {
        let found = hits_in(text, Context::TEXT);
        assert_eq!(found.len(), 1, "{text}");
        assert_eq!(found[0].2, Strength::Example, "{text}");
    }
}

#[test]
fn kinds_that_are_not_asked_for_are_left_out() {
    let mut hits = Hits(Vec::new());
    let text = b"bsn=999900055 NL73TEST0000000123 10:00:00 ada@made-up-mail.eu +442079460123";
    scan(text, Kinds::only(Kind::Iban), Context::TEXT, &mut hits);
    assert!(hits.0.iter().all(|hit| hit.kind == Kind::Iban) && hits.0.len() == 1);
}

proptest::proptest! {
    #[test]
    fn no_text_is_too_strange(text in "[0-9 @.,+%&;:\\-/_a-zA-Z\u{a0}\u{2011}\u{e9}\"]{0,200}") {
        for hit in hits_in(&text, Context::TEXT) {
            proptest::prop_assert!(!hit.1.is_empty());
        }
    }

    #[test]
    fn no_bytes_are_too_strange(bytes in proptest::collection::vec(proptest::num::u8::ANY, 0..300)) {
        let mut hits = Hits(Vec::new());
        scan(&bytes, Kinds::all(), Context::TEXT, &mut hits);
        for hit in hits.0 {
            proptest::prop_assert!(hit.start < hit.end && hit.end <= bytes.len());
        }
    }
}
