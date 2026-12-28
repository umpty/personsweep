use super::*;

/// Published examples, and numbers made for these tests: of people born in 1900
/// to 1909, or in a range that is not given out.
const VALID: &[(Kind, &str)] = &[
    (Kind::Card, "4111111111111111"),
    (Kind::Card, "378282246310005"),
    (Kind::Card, "6759649826438453"),
    (Kind::Iban, "NL91ABNA0417164300"),
    (Kind::Iban, "DE89370400440532013000"),
    (Kind::Iban, "NO9386011117947"),
    (Kind::Iban, "MT84MALT011000012345MTLCAST001S"),
    (Kind::Iban, "FR1420041010050500013M02606"),
    (Kind::NlBsn, "111222333"),
    (Kind::BeNrn, "85073003328"),
    (Kind::BeNrn, "17073003384"),
    // With 20 and 40 added to the month, and one without a known date.
    (Kind::BeNrn, "00210100119"),
    (Kind::BeNrn, "00410100162"),
    (Kind::BeNrn, "00000100166"),
    // With 60 added to the day.
    (Kind::SePnr, "0001610013"),
    (Kind::DeIdnr, "86095742719"),
    (Kind::FrNir, "255081416802538"),
    (Kind::FrNir, "253072B07300470"),
    (Kind::ItCf, "RSSMRA85T10A562S"),
    (Kind::ItCf, "RCCMNL83S18D969H"),
    (Kind::EsDni, "12345678Z"),
    (Kind::EsDni, "X1234567L"),
    (Kind::PtCc, "000000000ZZ4"),
    (Kind::PtNif, "123456789"),
    (Kind::PlPesel, "44051401359"),
    (Kind::SePnr, "8803200016"),
    (Kind::SePnr, "198112289841"),
    (Kind::DkCpr, "0707614285"),
    (Kind::FiHetu, "131052-308T"),
    (Kind::FiHetu, "131052A308T"),
    (Kind::IePps, "6433435F"),
    (Kind::IePps, "6433435FT"),
    (Kind::IePps, "6433435OA"),
    (Kind::IePps, "6433435IH"),
    (Kind::AtSvnr, "1237010180"),
    (Kind::CzRc, "7103192745"),
    (Kind::CzRc, "991231123"),
];

#[test]
fn accepts_what_is_published() {
    for (kind, value) in VALID {
        assert!(passes(*kind, value.as_bytes()), "{kind} {value}");
    }
}

/// The letters in front of the numbers of children, of Spaniards abroad and of
/// foreigners, of which only the last ones count in the check.
#[test]
fn knows_the_letters_and_signs_that_are_rare() {
    for value in [
        "K9900001L",
        "L9900001L",
        "M9900001L",
        "X9900001L",
        "Y9900001X",
        "Z9900001R",
    ] {
        assert!(passes(Kind::EsDni, value.as_bytes()), "{value}");
    }
    for sign in "-+ABCDEFYXWVU".chars() {
        assert!(
            passes(Kind::FiHetu, format!("010100{sign}901H").as_bytes()),
            "{sign}"
        );
    }
    for value in ["N9900001L", "010100G901H", "010100/901H"] {
        assert!(
            !passes(Kind::EsDni, value.as_bytes()) && !passes(Kind::FiHetu, value.as_bytes()),
            "{value}"
        );
    }
}

/// Every check digit catches a mistake in one digit, so no change of one digit
/// passes. The check of the Danish number does not exist any more, and the short
/// Czech ones have none.
#[test]
fn refuses_a_number_with_one_digit_changed() {
    for (kind, value) in VALID {
        if *kind == Kind::DkCpr || *kind == Kind::CzRc && value.len() == 9 {
            continue;
        }
        let bytes = value.as_bytes();
        for at in 0..bytes.len() {
            for digit in b'0'..=b'9' {
                if !bytes[at].is_ascii_digit() || bytes[at] == digit {
                    continue;
                }
                let mut changed = bytes.to_vec();
                changed[at] = digit;
                let passed = passes(*kind, &changed);
                // The Czech and Portuguese checks give ten and zero the same digit, the
                // Belgian one has two centuries, and the Swedish one leaves them out.
                let is_century = *kind == Kind::SePnr && value.len() == 12 && at < 2;
                let is_ambiguous =
                    is_century || matches!(kind, Kind::CzRc | Kind::PtNif | Kind::BeNrn);
                assert!(!passed || is_ambiguous, "{kind} {value} at {at}");
            }
        }
    }
}

#[test]
fn refuses_other_lengths_and_signs() {
    for kind in Kind::ALL {
        for value in [
            "",
            "1",
            "12345678901234567890123456789012345",
            "XXXXXXXXX",
            "\u{e9}\u{e9}\u{e9}\u{e9}",
        ] {
            assert!(!passes(*kind, value.as_bytes()), "{kind} {value}");
        }
    }
}

#[test]
fn refuses_fillers_and_impossible_dates() {
    for (kind, value) in [
        (Kind::NlBsn, "000000000"),
        (Kind::NlBsn, "001234569"),
        (Kind::Card, "0000000000000000"),
        (Kind::Iban, "NL00ABNA0000000000"),
        (Kind::PlPesel, "00000000000"),
        (Kind::SePnr, "0000000000"),
        (Kind::DkCpr, "3102611234"),
        (Kind::DkCpr, "0101010000"),
        (Kind::FiHetu, "310252-308Y"),
        (Kind::CzRc, "1103492745"),
        (Kind::PtNif, "500000000"),
        (Kind::DeIdnr, "01234567890"),
        (Kind::EsDni, "00000000T"),
    ] {
        assert!(!passes(kind, value.as_bytes()), "{kind} {value}");
    }
}

#[test]
fn a_lost_zero_in_front_of_a_dutch_number_is_put_back() {
    let short = (10_000_000..20_000_000)
        .map(|number: u32| number.to_string())
        .find(|number| passes(Kind::NlBsn, format!("0{number}").as_bytes()));
    assert!(passes(Kind::NlBsn, short.unwrap().as_bytes()));
}

#[test]
fn knows_the_lengths_of_all_countries() {
    let entries: Vec<&str> = IBANS.split(' ').collect();
    assert_eq!(entries.len(), 89);
    for (country, length) in [
        ("NL", 18),
        ("NO", 15),
        ("MT", 31),
        ("DE", 22),
        ("RU", 33),
        ("LC", 32),
    ] {
        assert_eq!(iban_length(country.as_bytes()), Some(length), "{country}");
    }
    assert_eq!(iban_length(b"XX"), None);
    let lengths = entries
        .iter()
        .filter_map(|entry| iban_length(&entry.as_bytes()[..2]));
    assert_eq!(lengths.clone().max(), Some(33));
    assert_eq!(lengths.min(), Some(SHORTEST_IBAN));
}
