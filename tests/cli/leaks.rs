//! No part of a value appears anywhere, whatever is asked and wherever the
//! value stands.

use super::{Place, TABLE};

const VALUES: [&str; 24] = [
    "999900055",
    "9999.00.055",
    "NL73TEST0000000123",
    "NL73 TEST 0000 0001 23",
    "4000 0000 0000 0101",
    "ada.kestrel@made-up-mail.eu",
    "+31 97 0123 4567",
    "00010100015",
    "99000001C",
    "010100-0123",
    "85.07.30-033.28",
    "ada.kestrel%40made-up-mail.eu",
    "8803200016",
    "1237 010180",
    "06-12345678",
    "+31612345678",
    "X-9900001-L",
    "ZRK QBB 01A01 Z999I",
    "99.000.001C",
    "NL 73 TEST 0000 0001 23",
    "ada@localhost",
    "klantNL73TEST0000000123",
    "backup-ada.kestrel@made-up-mail.eu-2026",
    "bank_4000000000000101_x",
];

/// Runs of five letters or digits of a value, without the words around it.
fn parts(value: &str) -> Vec<String> {
    let value = value
        .trim_start_matches("klant")
        .trim_start_matches("backup-")
        .trim_end_matches("-2026");
    let plain: Vec<char> = value.chars().filter(char::is_ascii_alphanumeric).collect();
    plain.windows(5).map(|part| part.iter().collect()).collect()
}

#[test]
fn no_part_of_a_value_is_shown() {
    for value in VALUES {
        let place = Place::new();
        let name = value.replace('/', "-");
        place.write("log", format!("bsn={value} iban {value} tel: {value} cpr {value} 10:00:00 {value} card={value}\n{value}\n"));
        place.write("table.csv", format!("{value},x\n{value},1\nx,{value}\n"));
        place.write("dump.sql", format!("CREATE TABLE `{value}` (`{value}` int);\nINSERT INTO `{value}` VALUES ('{value}');\nCOPY a (\"{value}\") FROM stdin;\n{value}\n\\.\n"));
        place.write(&format!("{name}/{name}.pdf"), "%PDF-1.7");
        place.write(&format!("{name}.txt"), "bsn 999900055");
        place.write(
            "accepted.toml",
            format!(
                "[[accept]]\npath = \"{value}\"\nkind = \"{value}\"\nreason = \"{value}\"\n{value}"
            ),
        );
        for arguments in [
            &["scan", "--possible", "."][..],
            &["scan", "--possible", "--verbose", "."],
            &["scan", "--possible", "--json", "."],
            &["scan", "--possible", "--sarif", "."],
            &["scan", "--possible", "--kinds", "pl-pesel", "."],
            &["scan", "--accept", "accepted.toml", "."],
            &["scan", value],
            &["scan", "--json", "--kinds", value, "."],
            &["scan", "--exclude", value, "--output", "nope/x", "."],
            &["scan", "--threads", value, "."],
            &["scan", "--max-unpacked", value, "."],
            &["scan", "--accept", value, "."],
            &["scan", "--output", &format!("{name}/no/x"), "."],
            &["scan", &format!("--{value}")],
            &["man", value],
            &[value],
        ] {
            let run = place.run(arguments);
            let shown = format!("{}{}", run.out, run.err);
            let plain: String = shown.chars().filter(char::is_ascii_alphanumeric).collect();
            for part in parts(value) {
                assert!(
                    !plain.contains(&part),
                    "{part} of {value} with {arguments:?}:\n{shown}"
                );
            }
        }
    }
}

#[test]
fn reading_changes_nothing() {
    let place = Place::with(&[("a.csv", TABLE), ("dir/b.log", "x")]);
    let before = place.names();
    let time = |name: &str| {
        std::fs::metadata(place.path(name))
            .and_then(|found| found.modified())
            .expect("a time")
    };
    let times = (time("a.csv"), time("dir"));
    place.run(&["scan", "."]);
    assert_eq!(place.names(), before);
    assert_eq!((time("a.csv"), time("dir")), times);
}
