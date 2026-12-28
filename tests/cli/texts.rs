use super::{Place, TABLE, found};

fn sure(content: impl AsRef<[u8]>) -> Vec<String> {
    let place = Place::new();
    place.write("file", content);
    let run = place.run(&["scan", "--json", "file"]);
    run.shows_nothing();
    let all = found(&run);
    all.iter()
        .map(|line| line.trim_start_matches("file | ").to_owned())
        .collect()
}

#[test]
fn a_log_is_read_by_line() {
    let log = "2026-05-01T10:00:00Z start\n\
2026-05-01T10:00:01Z login ada.kestrel@made-up-mail.eu from 10.0.0.1\n\
2026-05-01T10:00:02Z {\"order\": 999900055, \"iban\": \"NL73TEST0000000123\"}\n";
    assert_eq!(sure(log), ["text | email 1", "text | iban 1"]);
}

#[test]
fn text_of_windows_is_read() {
    let wide: Vec<u8> = "\u{feff}"
        .chars()
        .chain(TABLE.chars())
        .flat_map(|character| (character as u16).to_le_bytes())
        .collect();
    assert_eq!(
        sure(wide),
        ["column 2 (bsn) | nl-bsn 2", "column 3 (email) | email 2"]
    );
}

#[test]
fn a_file_with_zeros_after_a_crash_is_read() {
    let mut content = vec![0; 100_000];
    content.extend_from_slice(b"\nbsn=999900055\n");
    assert_eq!(sure(content), ["text | nl-bsn 1"]);
}

#[test]
fn the_name_of_a_file_is_looked_at() {
    let place = Place::with(&[
        ("dossier/bsn-999900055.txt", "nothing"),
        ("ada.kestrel@made-up-mail.eu/x", "bsn 999900018"),
    ]);
    let run = place.run(&["scan", "--json", "--possible", "."]);
    run.shows_nothing();
    let found = found(&run);
    assert_eq!(
        found,
        [
            "./***.*******@****-**-****.** | name | email 1",
            "./***.*******@****-**-****.**/x | text | nl-bsn 1",
            "./dossier/bsn-*********.txt | name | nl-bsn 1"
        ]
    );
    assert_eq!(run.of("finding")[0]["path_masked"], true);
}

#[test]
fn names_of_tables_and_columns_are_masked() {
    let dump = "INSERT INTO `t999900055` (`999900055 bsn`) VALUES ('999900055');\nINSERT INTO `999900055` (`x`) VALUES ('bsn 999900055');\n";
    assert_eq!(sure(dump).len(), 2);
}

#[test]
fn a_binary_file_is_read_for_loose_text_and_named() {
    let mut content: Vec<u8> = (0..4000_u32)
        .map(|at| at.wrapping_mul(31).to_le_bytes()[0])
        .collect();
    content.extend_from_slice(b"\0\0bsn=999900055\0\0");
    let place = Place::new();
    place.write("data", content);
    let run = place.run(&["scan", "--json", "data"]);
    assert_eq!(found(&run).len(), 1);
    assert_eq!(run.of("not_read")[0]["reason"], "binary");
}

#[test]
fn translations_of_programs_are_read() {
    // As msgfmt writes it: places and lengths of all strings, and then the strings.
    for count in [3, 40, 90, 2000_u32] {
        let strings = 28 + count * 16;
        let mut content = Vec::new();
        for number in [0x9504_12de, 0, count, 28, 28 + count * 8, 0, strings] {
            content.extend(number.to_le_bytes());
        }
        for at in 0..count * 2 {
            content.extend(8_u32.to_le_bytes());
            content.extend((strings + at * 9).to_le_bytes());
        }
        for _ in 0..count * 2 {
            content.extend_from_slice(b"Asked by\0");
        }
        content.extend_from_slice(b"bsn 999900055\0");
        let place = Place::new();
        place.write("django.mo", content);
        let run = place.run(&["scan", "--json", "django.mo"]);
        assert_eq!(
            (found(&run).len(), run.of("not_read").len()),
            (1, 0),
            "{count}"
        );
    }
}

#[test]
fn pictures_are_counted() {
    let place = Place::new();
    place.write("a.png", b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0");
    let run = place.run(&["scan", "a.png"]);
    assert_eq!(run.code, Some(0));
    assert!(
        run.out.contains("Not looked in: 1 picture\n"),
        "{}",
        run.out
    );
}

#[test]
fn a_database_says_how_to_read_it() {
    let place = Place::new();
    place.write("a.db", b"SQLite format 3\0\x10\0");
    let run = place.run(&["scan", "a.db"]);
    assert_eq!(run.code, Some(3));
    assert!(
        run.err.contains("sqlite3 FILE .dump | personsweep scan -"),
        "{}",
        run.err
    );
}
