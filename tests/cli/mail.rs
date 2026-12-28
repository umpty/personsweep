//! Mail as a format: what is encoded is decoded or named, whichever form it has.

use super::{Place, found};

fn run(name: &str, content: impl AsRef<[u8]>) -> super::Run {
    let place = Place::new();
    place.write(name, content);
    place.run(&["scan", "--json", name])
}

fn sure(name: &str, content: impl AsRef<[u8]>) -> Vec<String> {
    let cut = |line: &String| line.split_once(" | ").map(|(_, rest)| rest.to_owned());
    found(&run(name, content)).iter().filter_map(cut).collect()
}

/// The exit code and the reasons that were given for what was not read.
fn unread(name: &str, content: impl AsRef<[u8]>) -> (Option<i32>, Vec<String>) {
    let run = run(name, content);
    let reasons = run
        .of("not_read")
        .iter()
        .map(|line| line["reason"].as_str().unwrap_or_default().to_owned())
        .collect();
    (run.code, reasons)
}

/// A CSV file with numbers in base64, made here so that no word of it is a text.
fn csv() -> String {
    let bytes = b"bsn;999900055
bsn;999900018
bsn;999900006
";
    let sign = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for three in bytes.chunks(3) {
        let number = three
            .iter()
            .fold(0_u32, |all, byte| all << 8 | u32::from(*byte))
            << (8 * (3 - three.len()));
        for at in 0..=three.len() {
            text.push(char::from(sign[(number >> (18 - 6 * at) & 63) as usize]));
        }
        text.push_str(&"=".repeat(3 - three.len()));
    }
    text
}
const PICTURE: &str = "aGVsbG8gd29ybGQgdGhpcyBpcyBubyBwaWN0dXJl";

fn encoded() -> (Option<i32>, Vec<String>) {
    (Some(3), vec!["encoded".to_owned()])
}

#[test]
fn quoted_printable_goes_on_until_the_part_ends() {
    let mail = "Content-Type: text/plain; charset=utf-8\nContent-Transfer-Encoding: quoted-printable\n\nBeste Zork,\n\nBSN: 99990=\n0055\n\nBSN=3D999900018 en mail: ada.kestrel=\n@made-up-mail.eu\n";
    assert_eq!(sure("a.eml", mail), ["text | nl-bsn 2", "text | email 1"]);
    let multipart = "Content-Type: multipart/alternative; boundary=\"XX\"\n\n--XX\nContent-Type: text/plain\nContent-Transfer-Encoding: quoted-printable\n\nHallo,\n\nBSN: 99990=\n0055\n--XX\nContent-Type: text/plain\n\nbsn: 999900018=\nplain\n--XX--\n";
    assert_eq!(sure("a.eml", multipart), ["text | nl-bsn 2"]);
    // The next mail of a mailbox is plain again.
    let mailbox = "From a@example.org Mon Dec 28 10:00:00 2026\nContent-Transfer-Encoding: quoted-printable\n\nHallo,\n\nx\n\nFrom b@example.org Mon Dec 28 10:00:00 2026\nSubject: y\n\nbsn: 99990=\n0055\n";
    assert_eq!(sure("a.mbox", mailbox), Vec::<String>::new());
}

#[test]
fn decoding_adds_a_reading_and_never_replaces_one() {
    let head = "Content-Transfer-Encoding: quoted-printable\n\n";
    // `=99` is a letter in quoted-printable, and a digit in the line.
    assert_eq!(
        sure("a.eml", format!("{head}bsn=999900055\n")),
        ["text | nl-bsn 1"]
    );
    // A line that goes on, and then a line longer than the limit.
    let long = format!("bsn=999900055 {}\n", "x".repeat(1_300_000));
    assert_eq!(
        sure("b.eml", format!("{head}start=\n{long}")),
        ["text | nl-bsn 1"]
    );
    // The last line of the file ends in a sign for going on.
    assert_eq!(
        sure("c.eml", format!("{head}bsn: 99990=\n0055=")),
        ["text | nl-bsn 1"]
    );
}

#[test]
fn joined_lines_have_a_limit() {
    let head = "Content-Transfer-Encoding: quoted-printable\n\n";
    let body = format!(
        "{}\nbsn: 999900055\n",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa=\n".repeat(40_000)
    );
    assert_eq!(sure("a.eml", format!("{head}{body}")), ["text | nl-bsn 1"]);
}

#[test]
fn a_pdf_in_base64_is_named_and_a_picture_is_counted() {
    let csv = csv();
    let pdf = format!(
        "Content-Type: application/pdf; name=x.pdf\nContent-Transfer-Encoding: base64\n\n{csv}\n"
    );
    assert_eq!(unread("a.eml", pdf), encoded());
    for (kind, what) in [
        ("image/png", "picture"),
        ("audio/mpeg", "sound"),
        ("video/mp4", "film"),
        ("font/woff2", "font"),
    ] {
        let mail =
            format!("Content-Type: {kind}\nContent-Transfer-Encoding: base64\n\n{PICTURE}\n");
        let run = run("a.eml", mail);
        assert_eq!(run.code, Some(0), "{kind}");
        assert_eq!(run.of("summary")[0]["media"][what], 1, "{kind}");
    }
}

#[test]
fn base64_is_found_in_every_piece_of_text_and_every_cell() {
    let csv = csv();
    let data = format!("data:text/csv;base64,{csv}");
    // A long line, with a picture first and the content second.
    let long = format!(
        "{{\"a\":\"data:image/png;base64,{PICTURE}\",\"b\":\"{data}\",\"c\":\"{}\"}}\n",
        "x".repeat(3_000_000)
    );
    assert_eq!(unread("a.json", long), encoded());
    let second = format!("<img src=\"data:image/png;base64,{PICTURE}\"><a href=\"{data}\">x</a>\n");
    assert_eq!(unread("a.html", second), encoded());
    let cell = format!("id;file\n1;\"{data}\"\n2;\"{data}\"\n");
    assert_eq!(unread("a.csv", cell), encoded());
    let insert = format!("INSERT INTO a (id, file) VALUES (1, '{data}');\n");
    assert_eq!(unread("a.sql", insert), encoded());
    let folded = format!("Content-Type: text/csv\nContent-Transfer-Encoding:\n base64\n\n{csv}\n");
    assert_eq!(unread("a.eml", folded), encoded());
    let picture = format!("<img src=\"data:image/png;base64,{PICTURE}\">\n");
    assert_eq!(unread("b.html", picture).0, Some(0));
}

#[test]
fn a_double_colon_is_no_ldif_without_its_start() {
    let makefile = "all:: diff-highlight\ninstall:: ABCDEFGH\n";
    assert_eq!(unread("Makefile", makefile).0, Some(0));
    let ldif =
        "dn: cn=Zork,dc=example,dc=org\ncn: Zork\nmail:: YWRhLmtlc3RyZWxAbWFkZS11cC1tYWlsLmV1\n";
    assert_eq!(unread("a.ldif", ldif), encoded());
}

#[test]
fn a_key_with_a_word_for_a_number_is_no_label() {
    let rows: String = (0..330)
        .map(|at| (100_000_000 + at).to_string() + ";x\n")
        .collect();
    for name in ["bsn_id", "person_id", "tax_id", "persoon_id"] {
        let table = format!("{name};naam\n{rows}");
        assert_eq!(sure("a.csv", &table), Vec::<String>::new(), "{name}");
        let log: String = (0..330)
            .map(|at| {
                "2026-05-01 10:00:00 ".to_owned()
                    + name
                    + "="
                    + &(100_000_000 + at).to_string()
                    + " x\n"
            })
            .collect();
        assert_eq!(sure("a.log", log), Vec::<String>::new(), "{name}");
    }
}

#[test]
fn a_line_that_says_from_does_not_end_a_mail() {
    let csv = csv();
    let mail = format!(
        "Subject: x\n\nFrom Monday on we work.\n\nContent-Transfer-Encoding: base64\n\n{csv}\n"
    );
    assert_eq!(unread("a.eml", mail), encoded());
    let body = "Content-Transfer-Encoding: quoted-printable\n\nFrom our side all is fine.\n\nBSN: 99990=\n0055\n";
    assert_eq!(sure("a.eml", body), ["text | nl-bsn 1"]);
    // A real line of a mailbox has a date with a time, behind an empty line.
    let mailbox = "From a@example.org Mon Dec 28 10:00:00 2026\nSubject: x\n\nHallo\n\nFrom b@example.org Mon Dec 28 10:00:00 2026\nContent-Transfer-Encoding: quoted-printable\n\nBSN: 99990=\n0055\n";
    assert_eq!(sure("a.mbox", mailbox), ["text | nl-bsn 1"]);
}

#[test]
fn a_mail_is_known_wherever_its_headers_stand() {
    let csv = csv();
    let part = format!("Content-Type: text/csv\nContent-Transfer-Encoding: base64\n\n{csv}\n");
    // After an empty line, behind another mail without a line of a mailbox, and
    // inside a part that says it is text.
    assert_eq!(unread("a.eml", format!("\n{part}")), encoded());
    assert_eq!(
        unread(
            "b.mbox",
            format!("Subject: a\n\nHello\n\nSubject: b\n{part}")
        ),
        encoded()
    );
    let attached = format!(
        "Content-Type: multipart/mixed; boundary=XX\n\n--XX\nContent-Type: text/plain\n\nSubject: inner\n{part}\n--XX--\n"
    );
    assert_eq!(unread("c.eml", attached), encoded());
    for kind in [
        "multipart/mixed; boundary = \"b1\"",
        "multipart/mixed; boundary*0=\"b1\"",
    ] {
        let mail = format!(
            "Content-Type: {kind}\n\n--b1\nContent-Transfer-Encoding: quoted-printable\n\nHello,\n\nBSN: 99990=\n0055\n--b1--\n"
        );
        assert_eq!(sure("d.eml", mail), ["text | nl-bsn 1"], "{kind}");
    }
    // What the encoding says is not known is named as well.
    let unknown = "Content-Transfer-Encoding: x-uuencode\n\nbegin 644 a.csv\n";
    assert_eq!(unread("e.eml", unknown), encoded());
    let comment =
        format!("Content-Type: text/csv\nContent-Transfer-Encoding: base64 (as said)\n\n{csv}\n");
    assert_eq!(unread("f.eml", comment), encoded());
}

#[test]
fn a_wrapped_value_of_ldif_is_named() {
    let value = "YWRhLmtlc3RyZWxAbWFkZS11cC1tYWlsLmV1".repeat(2);
    let wrapped = format!(
        "dn: cn=Zork,dc=example,dc=org\ndescription:: {}\n {}\n",
        &value[..70],
        &value[70..]
    );
    assert_eq!(unread("a.ldif", wrapped), encoded());
}

#[test]
fn a_hard_space_of_the_older_encoding_is_a_separator() {
    let iban = b"IBAN: NL73\xa0TEST\xa00000\xa00001\xa023\n";
    assert_eq!(sure("a.txt", iban), ["text | iban 1"]);
    let mail = "Content-Type: text/plain; charset=iso-8859-1\nContent-Transfer-Encoding: quoted-printable\n\nIBAN: NL73=A0TEST=A00000=A00001=A023\n";
    assert_eq!(sure("a.eml", mail), ["text | iban 1"]);
}

#[test]
fn parts_inside_parts_have_a_depth_that_is_read() {
    let mut mail: String = (0..3000)
        .map(|at| {
            "Content-Type: multipart/mixed; boundary=b".to_owned()
                + &at.to_string()
                + "\n\n--b"
                + &at.to_string()
                + "\n"
        })
        .collect();
    mail.push_str("Subject: x\n\nHello\n");
    let (code, reasons) = unread("a.eml", mail);
    assert_eq!(code, Some(3));
    assert_eq!(reasons, ["too_deep"]);
}
