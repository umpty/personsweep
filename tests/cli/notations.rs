//! The ways in which people write the same number, and what only looks like one.

use super::Place;

/// The kinds that are found in a text: those that are sure, and the others.
fn kinds(text: &str) -> (Vec<String>, Vec<String>) {
    let place = Place::new();
    place.write("a.txt", text);
    let run = place.run(&["scan", "--json", "--possible", "a.txt"]);
    let of = |certainty: &str| {
        let lines = run.of("finding");
        let fits = lines.iter().filter(|line| line["certainty"] == certainty);
        fits.map(|line| line["kind"].as_str().unwrap_or_default().to_owned())
            .collect()
    };
    (of("sure"), of("possible"))
}

/// A label, the kind and the ways to write a number. All are valid by their check,
/// and of days that say nothing.
const NOTATIONS: &[(&str, &str, &[&str])] = &[
    (
        "dni",
        "es-dni",
        &[
            "99000001C",
            "99000001-C",
            "99000001 C",
            "99.000.001C",
            "99.000.001-C",
            "99.000.001 C",
        ],
    ),
    (
        "nie",
        "es-dni",
        &[
            "X9900001L",
            "X-9900001-L",
            "X-9900001L",
            "X 9900001 L",
            "x9900001l",
        ],
    ),
    (
        "codice fiscale",
        "it-cf",
        &[
            "ZRKQBB01A01Z999I",
            "ZRK QBB 01A01 Z999I",
            "ZRKQBB 01A01 Z999I",
            "ZRKQBB 01A01Z999I",
            "ZRKQBB01A01 Z999I",
            "zrk qbb 01a01 z999i",
        ],
    ),
    (
        "svnr",
        "at-svnr",
        &[
            "9990010101",
            "9990 010101",
            "9990 01 01 01",
            "9990 01.01.01",
            "9990/01.01.01",
            "9990-010101",
        ],
    ),
    (
        "rodne cislo",
        "cz-rc",
        &["8803200021", "880320/0021", "880320 / 0021", "880320 0021"],
    ),
    (
        "cpr",
        "dk-cpr",
        &[
            "0101800123",
            "010180-0123",
            "010180 0123",
            "01-01-80-0123",
            "01.01.80-0123",
            "01 01 80 0123",
            "010180 - 0123",
        ],
    ),
    (
        "rijksregisternummer",
        "be-nrn",
        &[
            "01020303309",
            "01.02.03-033.09",
            "010203-033.09",
            "010203-033-09",
            "01.02.03 033 09",
            "010203 03309",
        ],
    ),
    (
        "bsn",
        "nl-bsn",
        &[
            "999900055",
            "9999.00.055",
            "9999 00 055",
            "999 900 055",
            "999-900-055",
            "99.99.00.055",
        ],
    ),
    ("steuer id", "de-idnr", &["99012345688", "99 012 345 688"]),
    (
        "iban",
        "iban",
        &[
            "NL73TEST0000000123",
            "NL73 TEST 0000 0001 23",
            "NL 73 TEST 0000 0001 23",
            "NL 73TEST0000000123",
        ],
    ),
    ("pesel", "pl-pesel", &["00010100015"]),
    (
        "hetu",
        "fi-hetu",
        &[
            "010100-901H",
            "010100A901H",
            "010100Y901H",
            "010100F901H",
            "010100+901H",
        ],
    ),
    (
        "numero cc",
        "pt-cc",
        &["990000011AB6", "99000001 1 AB6", "99000001 1AB6"],
    ),
    (
        "card",
        "card",
        &[
            "4000000000000101",
            "4000 0000 0000 0101",
            "4000-0000-0000-0101",
        ],
    ),
    (
        "mobiel",
        "phone",
        &[
            "06-87765401",
            "06 87 76 54 01",
            "0687765401",
            "+31 6 87765401",
            "+31.687765401",
            "(06) 87765401",
            "0031 6 87765401",
        ],
    ),
];

#[test]
fn a_number_with_a_label_is_sure_in_every_notation() {
    let mut wrong = Vec::new();
    for (label, kind, values) in NOTATIONS {
        for value in *values {
            for text in [
                format!("{label}: {value}\n"),
                format!("{label}={value}, ok"),
                format!("naam;{label}\nx;{value}\ny;{value}\n"),
            ] {
                if kinds(&text).0 != [*kind] {
                    wrong.push(text);
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_form_that_nothing_else_has_is_sure_without_a_label() {
    for (value, kind) in [
        ("X-9900001-L", "es-dni"),
        ("99.000.001C", "es-dni"),
        ("ZRK QBB 01A01 Z999I", "it-cf"),
        ("01.02.03-033.09", "be-nrn"),
        ("NL 73 TEST 0000 0001 23", "iban"),
        ("010100Y901H", "fi-hetu"),
    ] {
        assert_eq!(
            kinds(&format!("Asked by {value} about a case")).0,
            [kind],
            "{value}"
        );
    }
}

#[test]
fn a_phone_number_as_it_is_dialled_is_possible() {
    for value in [
        "06-12345678",
        "06 12 34 56 78",
        "020 794 6012",
        "(020) 794 6012",
        "0171/1234567",
    ] {
        let (sure, possible) = kinds(&format!("Bel mij op {value} of mail"));
        assert_eq!(
            (sure.len(), possible),
            (0, vec!["phone".to_owned()]),
            "{value}"
        );
    }
    for value in [
        "06-05-2026",
        "0.12345678",
        "00 12 34 56 78",
        "05-12-2026 10",
        "0123456789",
    ] {
        assert_eq!(
            kinds(&format!("Bel mij op {value} of mail"))
                .1
                .iter()
                .filter(|kind| *kind == "phone")
                .count(),
            0,
            "{value}"
        );
    }
}

/// A hundred rows of each, as a table and as a log. None of them is of a person.
#[test]
fn numbers_of_nobody_are_never_sure() {
    let mut state = 7_u64;
    let mut random = move |most: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % most
    };
    let valid = |number: &u64| {
        let digits = number.to_string().into_bytes();
        let sum: i64 = digits
            .iter()
            .zip([9, 8, 7, 6, 5, 4, 3, 2, -1])
            .map(|(digit, weight)| i64::from(digit - b'0') * weight)
            .sum();
        sum % 11 == 0
    };
    let organizations: Vec<u64> = (850_000_000..).filter(valid).take(100).collect();
    let sets: [(&str, Vec<String>); 8] = [
        (
            "longitude",
            (0..100)
                .map(|_| format!("+{}.{:08}", random(179), random(100_000_000)))
                .collect(),
        ),
        (
            "plus of 11 digits",
            (0..100)
                .map(|_| format!("+{}{:010}", random(9) + 1, random(10_000_000_000)))
                .collect(),
        ),
        (
            "plus of 10 digits",
            (0..100)
                .map(|_| format!("+{}{:09}", random(9) + 1, random(1_000_000_000)))
                .collect(),
        ),
        (
            "latitude of one city",
            (0..100)
                .map(|_| format!("+52.{:08}", random(100_000_000)))
                .collect(),
        ),
        (
            "message without a label",
            (0..100)
                .map(|_| {
                    format!(
                        "<202605011{:09}.zork@mail.made-up-shop.nl>",
                        random(1_000_000_000)
                    )
                })
                .collect(),
        ),
        ("rsin", organizations.iter().map(u64::to_string).collect()),
        (
            "order",
            (0..3000)
                .map(|at| {
                    format!(
                        "26{:02}{:02}-{:03}-{:02}",
                        at % 12 + 1,
                        at % 28 + 1,
                        random(1000),
                        random(100)
                    )
                })
                .collect(),
        ),
        (
            "message",
            (0..100)
                .map(|_| {
                    format!(
                        "msgid=<{:08x}.{:06}@mail.made-up-shop.nl>",
                        random(1 << 31),
                        random(1_000_000)
                    )
                })
                .collect(),
        ),
    ];
    for (name, values) in sets {
        let log: Vec<String> = values
            .iter()
            .map(|value| format!("2026-05-01 10:00:00 INFO done {value} in 7 ms\n"))
            .collect();
        let table: Vec<String> = values
            .iter()
            .map(|value| format!("7;{value};x\n"))
            .collect();
        for text in [log.concat(), format!("nr;waarde;rest\n{}", table.concat())] {
            assert_eq!(kinds(&text).0, [] as [String; 0], "{name}");
        }
    }
}

#[test]
fn phone_numbers_of_a_whole_column_are_sure() {
    let rows: Vec<String> = (10..40)
        .map(|at| format!("{at};+316877654{at}\n"))
        .collect();
    assert_eq!(kinds(&format!("nr;waarde\n{}", rows.concat())).0, ["phone"]);
    assert_eq!(
        kinds("2026-05-01 10:00:00 sms to +31687765401 sent").0,
        ["phone"]
    );
}
