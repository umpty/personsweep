//! Forms that real programs write, and what is told when something is not read.

use super::{Place, found};

/// `place kind values` of what is found, with what was asked for.
fn finds(name: &str, content: impl AsRef<[u8]>, extra: &[&str]) -> Vec<String> {
    let place = Place::new();
    place.write(name, content);
    let mut arguments = vec!["scan", "--json"];
    arguments.extend(extra);
    arguments.push(name);
    let run = place.run(&arguments);
    let cut = |line: &String| line.split_once(" | ").map(|(_, rest)| rest.to_owned());
    found(&run).iter().filter_map(cut).collect()
}

fn sure(name: &str, content: impl AsRef<[u8]>) -> Vec<String> {
    finds(name, content, &[])
}

/// The reasons that were given for what was not read, and the exit code.
fn unread(name: &str, content: impl AsRef<[u8]>) -> (Option<i32>, Vec<String>) {
    let place = Place::new();
    place.write(name, content);
    let run = place.run(&["scan", "--json", name]);
    let reasons = run
        .of("not_read")
        .iter()
        .map(|line| line["reason"].as_str().unwrap_or_default().to_owned())
        .collect();
    (run.code, reasons)
}

const BSNS: [&str; 4] = ["999900055", "999900018", "999900006", "999900031"];

#[test]
fn a_whole_number_with_a_decimal_point_is_that_number() {
    for ending in [".0", ".00"] {
        let csv: String = BSNS.map(|bsn| bsn.to_owned() + ending + "\n").concat();
        assert_eq!(
            sure("a.csv", format!("bsn\n{csv}")),
            ["column 1 (bsn) | nl-bsn 4"],
            "{ending}"
        );
        let json: String = BSNS
            .map(|bsn| "{\"bsn\": ".to_owned() + bsn + ending + "}\n")
            .concat();
        assert_eq!(sure("a.json", json), ["text | nl-bsn 4"], "{ending}");
        let xml = format!("<bsn>999900055{ending}</bsn>\n");
        assert_eq!(sure("a.xml", xml), ["text | nl-bsn 1"], "{ending}");
    }
    // A longer decimal or a version is still no number of a person.
    let others = "bsn=999900055.01\nbsn=999900055.0.1\nbsn=1.999900055.0\n";
    assert_eq!(sure("a.log", others), Vec::<String>::new());
}

#[test]
fn encoded_mail_is_never_passed_in_silence() {
    let head = "Subject: export\nMIME-Version: 1.0\n";
    let base64 = format!(
        "{head}Content-Type: text/csv; name=x.csv\nContent-Transfer-Encoding: base64\n\nYnNuOzk5OTkwMDA1NQpic246OTk5OTAwMDE4CmJzbjs5OTk5MDAwMDYK\n"
    );
    assert_eq!(
        unread("a.eml", base64),
        (Some(3), vec!["encoded".to_owned()])
    );
    let first = format!(
        "{head}Content-Transfer-Encoding: base64\nContent-Type: application/octet-stream\n\nYnNuOzk5OTkwMDA1NQpic246OTk5OTAwMDE4CmJzbjs5OTk5MDAwMDYK\n"
    );
    assert_eq!(unread("a.eml", first).0, Some(3));
    let picture = format!(
        "{head}Content-Type: image/png\nContent-Transfer-Encoding: base64\n\niVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==\n"
    );
    assert_eq!(unread("a.eml", picture).0, Some(0));
    let data = "<a href=\"data:text/csv;base64,YnNuOzk5OTkwMDA1NQpic246OTk5OTAwMDE4Cg==\">x</a>\n";
    assert_eq!(
        unread("a.html", data),
        (Some(3), vec!["encoded".to_owned()])
    );
    let image = "<img src=\"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==\">\n";
    assert_eq!(unread("a.html", image).0, Some(0));
    let ldif =
        "dn: cn=Zork,dc=example,dc=org\ncn: Zork\nmail:: YWRhLmtlc3RyZWxAbWFkZS11cC1tYWlsLmV1\n";
    assert_eq!(
        unread("a.ldif", ldif),
        (Some(3), vec!["encoded".to_owned()])
    );
}

#[test]
fn quoted_printable_is_joined_and_decoded() {
    let mail = "Content-Type: text/plain; charset=utf-8\nContent-Transfer-Encoding: quoted-printable\n\nbsn: 9999=\n00055\nmail: ada.kestrel=40made-up-mail.eu\n";
    assert_eq!(sure("a.eml", mail), ["text | nl-bsn 1", "text | email 1"]);
}

#[test]
fn escapes_of_json_and_html_are_decoded() {
    let phone = "{\"PhoneNumber\":\"\\u002B31612345678\"}\n".repeat(20);
    assert_eq!(sure("a.json", phone), ["text | phone 20"]);
    let mail = "{\"mail\":\"ada.kestrel\\u0040made-up-mail.eu\"}\n".repeat(3);
    assert_eq!(sure("a.json", mail), ["text | email 3"]);
    let html = "<td>Phone: &#43;31612345678</td>\n<td>Phone: &#x2B;31612345678</td>\n";
    assert_eq!(sure("a.html", html), ["text | phone 2"]);
    let query = "/call?phone=%2B31612345678\n/call?phone=%2b31612345678\n";
    assert_eq!(sure("a.log", query), ["text | phone 2"]);
    let slash = "{\"bsn\":\"99990\\/0055\"}\n";
    assert_eq!(sure("a.json", slash), Vec::<String>::new());
}

#[test]
fn the_name_of_a_column_that_is_an_id_still_counts_the_numbers() {
    let table = format!(
        "id;naam\n{}",
        "999900055;Zork\n999900018;Quibble\n".repeat(2)
    );
    let possible = finds("a.csv", &table, &["--possible"]);
    assert!(
        possible.iter().any(|line| line.contains("nl-bsn")),
        "{possible:?}"
    );
    let orders = format!(
        "order_id;naam\n{}",
        "999900055;Zork\n999900018;Quibble\n".repeat(2)
    );
    assert_eq!(
        finds("b.csv", &orders, &["--possible"]),
        Vec::<String>::new()
    );
}

#[test]
fn a_copy_in_csv_form_is_read_by_column() {
    let dump = "COPY public.klant (id, bsn, mobiel) FROM stdin WITH (FORMAT csv);\n1,999900055,06-87765401\n2,999900018,\"06-87765402\"\n\\.\n";
    assert_eq!(
        sure("a.sql", dump),
        [
            "table klant, column bsn | nl-bsn 2",
            "table klant, column mobiel | phone 2"
        ]
    );
}

#[test]
fn headings_with_something_behind_them_are_labels() {
    for heading in [
        "BSN (9 cijfers)",
        "[bsn]",
        "Burgerservicenummer 1",
        "BSN/sofinummer",
    ] {
        let table = format!("Naam;{heading}\nZork;999900055\nQuibble;999900018\n");
        assert_eq!(
            sure("a.csv", table),
            [format!("column 2 ({heading}) | nl-bsn 2")],
            "{heading}"
        );
    }
    let phones = "Naam;Telefoon (mobiel);Telefoon 1\nZork;06-87765401;06-87765402\nQuibble;06-87765403;06-87765404\n";
    assert_eq!(
        sure("a.csv", phones),
        [
            "column 2 (Telefoon (mobiel)) | phone 2",
            "column 3 (Telefoon 1) | phone 2"
        ]
    );
}

#[test]
fn headings_are_looked_for_below_a_long_title() {
    let title = "Rapport van de maand\n".repeat(10);
    let table = format!("{title}Naam;BSN\nZork;999900055\nQuibble;999900018\n");
    assert_eq!(sure("a.csv", table), ["column 2 (BSN) | nl-bsn 2"]);
}

#[test]
fn a_word_for_a_national_number_in_code_is_no_label() {
    let code = "phoneNumber.setNationalNumber(999900055);\nphone.setNationalNumber(999900018);\n";
    assert_eq!(sure("a.java", code), Vec::<String>::new());
    let json = "{\"nationalNumber\": 999900055}\n{\"nationalNumber\": 999900018}\n";
    assert_eq!(sure("a.json", json), Vec::<String>::new());
}

#[test]
fn what_is_not_opened_is_told_as_it_was() {
    let place = Place::new();
    let mut zip = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cli/archives/stored.zip"),
    )
    .expect("the file is read");
    zip.extend(b"something behind the end\n");
    place.write("a.zip", zip);
    let run = place.run(&["scan", "--json", "a.zip"]);
    let message = run.of("not_read")[0]["message"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(message.contains("not opened"), "{message}");
    assert!(!message.contains("read up to there"), "{message}");
}

#[test]
fn the_objects_of_a_repository_in_a_tar_are_named_as_such() {
    let place = Place::new();
    let tar = {
        let mut archive = Vec::new();
        let content = b"x\x9c\x4b\xca\xc9\x4f\x52\x30\x34\x60\x00\x00\x0a\x6b\x02\x5c";
        let mut header = [0_u8; 512];
        let name = b"repo/.git/objects/1d/1b649572f8cd0c2f3b8b2e3b8a1b3d4f5e6a7b";
        header[..name.len()].copy_from_slice(name);
        header[100..107].copy_from_slice(b"0000644");
        let size = format!("{:011o}", content.len());
        header[124..135].copy_from_slice(size.as_bytes());
        header[156] = b'0';
        header[257..262].copy_from_slice(b"ustar");
        header[148..156].copy_from_slice(b"        ");
        let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
        header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        archive.extend(header);
        archive.extend(content);
        archive.resize(archive.len() + (512 - content.len() % 512) % 512 + 1024, 0);
        archive
    };
    place.write("a.tar", tar);
    let run = place.run(&["scan", "--json", "a.tar"]);
    let message = run.of("not_read")[0]["message"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        message.contains("Scan the repository itself, unpacked"),
        "{message}"
    );
}
