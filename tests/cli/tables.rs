//! Tables as programs write them. The names of the columns say what the numbers
//! are, wherever they stand.

use std::path::Path;

use super::{Place, found};

/// What is found in one file with this content, as `place kind values`.
fn sure(name: &str, content: impl AsRef<[u8]>) -> Vec<String> {
    let place = Place::new();
    place.write(name, content);
    let run = place.run(&["scan", "--json", name]);
    assert_eq!(run.err, "", "{name}");
    let cut = |line: &String| line.split_once(" | ").map(|(_, rest)| rest.to_owned());
    found(&run).iter().filter_map(cut).collect()
}

/// Made by openpyxl, xlsxwriter, python-docx and odfpy. The one of xlsxwriter has a
/// title above the table and accounts of which a part is in another colour.
#[test]
fn tables_in_documents_are_read_by_column() {
    let archives = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cli/archives");
    for name in [
        "openpyxl.xlsx",
        "xlsxwriter.xlsx",
        "table.docx",
        "odfpy.ods",
    ] {
        let content = std::fs::read(archives.join(name)).expect("the file is read");
        assert_eq!(
            sure(name, content),
            [
                "column 2 (BSN) | nl-bsn 40",
                "column 3 (Mobiel) | phone 40",
                "column 4 (Rekeningnummer) | iban 40"
            ],
            "{name}"
        );
    }
}

#[test]
fn one_column_or_a_title_above_it_is_enough() {
    let numbers = "999900055\r\n999900018\r\n999900006\r\n";
    assert_eq!(
        sure("a.csv", format!("BSN\r\n{numbers}")),
        ["column 1 (BSN) | nl-bsn 3"]
    );
    assert_eq!(
        sure("a.csv", format!("Leden van mei\r\n\r\nBSN\r\n{numbers}")),
        ["column 1 (BSN) | nl-bsn 3"]
    );
    // Lines that end as on the first Macs, which Excel still writes.
    let old = format!("BSN\r{}", numbers.replace('\n', ""));
    assert_eq!(sure("a.csv", old), ["column 1 (BSN) | nl-bsn 3"]);
    let table =
        "Leden van mei\n\nNaam;BSN;Plaats\nZork;999900055;Quibble\nKestrel;999900018;Quibble\n";
    assert_eq!(sure("a.csv", table), ["column 2 (BSN) | nl-bsn 2"]);
    assert_eq!(
        sure("a.csv", "Naam;Zork\nBSN;999900055\nPlaats;Quibble\n"),
        ["column 2 | nl-bsn 1"]
    );
}

#[test]
fn a_label_can_stand_on_the_line_above() {
    let form =
        "Naam:\nZork\n\nBurgerservicenummer:\n999900055\nTelefoon\n\n06-87765401\n999900018\n";
    assert_eq!(sure("a.txt", form), ["text | nl-bsn 1", "text | phone 1"]);
}

#[test]
fn statements_in_any_case_are_not_columns() {
    let row = "Insert into K (NAAM,BSN,MOBIEL) values ('Zork','999900055','06-87765401');\n";
    assert_eq!(
        sure("a.sql", row.repeat(4)),
        [
            "table K, column BSN | nl-bsn 4",
            "table K, column MOBIEL | phone 4"
        ]
    );
}

/// As `psql` and `mariadb --table` print it.
#[test]
fn tables_that_are_drawn_are_read_by_column() {
    let postgres = " id |    bsn    |   mobiel    \n----+-----------+-------------\n  1 | 999900055 | 06-87765401\n  2 | 999900018 | \n(2 rows)\n\n";
    assert_eq!(
        sure("a.txt", postgres),
        ["column 2 (bsn) | nl-bsn 2", "column 3 (mobiel) | phone 1"]
    );
    let expanded = "-[ RECORD 1 ]-----\nid     | 1\nbsn    | 999900055\n-[ RECORD 2 ]-----\nid     | 2\nbsn    | 999900018\nmail   | \n-[ RECORD 3 ]-----\nid     | 3\nbsn    | \nmail   | \n";
    assert_eq!(sure("a.txt", expanded), ["column 2 | nl-bsn 2"]);
    let mariadb = "+----+-----------+-------------+\n| id | bsn       | mobiel      |\n+----+-----------+-------------+\n|  1 | 999900055 | 06-87765401 |\n|  2 | 999900018 | NULL        |\n+----+-----------+-------------+\n";
    assert_eq!(
        sure("a.txt", mariadb),
        ["column 3 (bsn) | nl-bsn 2", "column 4 (mobiel) | phone 1"]
    );
}

#[test]
fn names_in_an_older_encoding_are_labels() {
    let numbers = "Zork;612877654\r\nQuibble;612877655\r\n";
    let new = format!("Nombre;M\u{f3}vil\r\n{numbers}");
    let old: Vec<u8> = new
        .chars()
        .map(|character| u8::try_from(character).expect("latin1"))
        .collect();
    assert_eq!(sure("new.csv", &new), sure("old.csv", old));
    assert_eq!(sure("new.csv", new), ["column 2 (M\u{f3}vil) | phone 2"]);
    assert_eq!(
        sure("a.txt", b"Asked by Zork\nTel\xe9fono m\xf3vil: 612877654\n"),
        ["text | phone 1"]
    );
}

/// Nothing in it says that a backslash takes the meaning of a quote away.
#[test]
fn a_dump_without_a_name_can_have_escapes() {
    let dump = "INSERT INTO klanten (id, naam, bsn, mobiel) VALUES (1,'O\\'Brien','999900055','06-87765401'),(2,'it\\'s, or not','999900018','06-87765402');\n";
    assert_eq!(
        sure("a.sql", dump),
        [
            "table klanten, column bsn | nl-bsn 2",
            "table klanten, column mobiel | phone 2"
        ]
    );
    // And here it does not, as in PostgreSQL and SQLite.
    let dump = "INSERT INTO paden (pad, bsn) VALUES ('C:\\zork\\','999900055'),('D:\\',NULL),('E:\\','999900018');\n";
    assert_eq!(sure("a.sql", dump), ["table paden, column bsn | nl-bsn 2"]);
}

#[test]
fn backticks_say_that_a_dump_has_escapes() {
    // Without them this looks like the end of the value, with two numbers behind it.
    let dump = "INSERT INTO `klanten` (`naam`, `bsn`) VALUES ('zei \\', 5, 6','999900055');\n";
    assert_eq!(
        sure("a.sql", dump),
        ["table klanten, column bsn | nl-bsn 1"]
    );
}

/// The text `bsn 999900055 van Zork` as `sqlite3 .dump` writes a blob.
#[test]
fn blobs_in_hexadecimal_are_read() {
    let hexadecimal: Vec<String> = "bsn 999900055 van Zork"
        .bytes()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let dump = format!(
        "PRAGMA foreign_keys=OFF;\nBEGIN TRANSACTION;\nCREATE TABLE brieven(id int, inhoud blob);\nINSERT INTO brieven VALUES(1,X'{}');\nCOMMIT;\n",
        hexadecimal.concat()
    );
    assert_eq!(
        sure("a.sql", dump),
        ["table brieven, column inhoud | nl-bsn 1"]
    );
}

/// A file inside a value is told like one on the disk, unless it is a picture.
#[test]
fn a_blob_that_is_no_text_is_told() {
    let noise: Vec<u8> = (0..2000_u32)
        .map(|at| at.wrapping_mul(2_654_435_761).to_be_bytes()[0])
        .collect();
    let picture = [&b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"[..], &noise].concat();
    for (content, code) in [(noise, 3), (picture, 0)] {
        let hexadecimal: Vec<String> = content.iter().map(|byte| format!("{byte:02x}")).collect();
        let place = Place::new();
        place.write(
            "a.sql",
            format!("INSERT INTO a VALUES (1, 0x{});\n", hexadecimal.concat()),
        );
        assert_eq!(place.run(&["scan", "a.sql"]).code, Some(code));
    }
}

/// `pg_dump --data-only` starts with the rows of a table, and has no definition.
#[test]
fn a_dump_that_starts_with_rows_is_read_by_statement() {
    let mut copy =
        String::from("--\n-- PostgreSQL database dump\n--\n\nSET client_encoding = 'UTF8';\n\n");
    copy.push_str("COPY public.orders (id, customer, number) FROM stdin;\n");
    copy.extend((0..80).map(|number| format!("{number}\t{number}\t{}\n", 300_000_001 + number)));
    copy.push_str("\\.\n\nCOPY public.klant (id, bsn, mail) FROM stdin;\n");
    copy.push_str("1\t999900055\tada.kestrel@made-up-mail.eu\n2\t999900018\tzork.quibble@made-up-mail.eu\n\\.\n");
    assert_eq!(
        sure("data.sql", copy),
        [
            "table klant, column bsn | nl-bsn 2",
            "table klant, column mail | email 2"
        ]
    );
}

/// A line of a program that has a word for phones in it is no name of a column.
#[test]
fn code_next_to_a_value_is_no_label() {
    let line = "E:\"Opera Mobile\",F:{A:1287100800,B:1300752e3}\n";
    assert_eq!(sure("browsers.mjs", line.repeat(6)), Vec::<String>::new());
}

/// A table on a slide, as a presentation has it.
#[test]
fn a_table_on_a_slide_is_read_by_column() {
    let archives = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cli/archives");
    let content = std::fs::read(archives.join("slide.pptx")).expect("the file is read");
    assert_eq!(sure("slide.pptx", content), ["column 2 (BSN) | nl-bsn 3"]);
}
