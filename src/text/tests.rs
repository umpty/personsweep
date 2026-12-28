use super::*;
use crate::finding::{Certainty, Finding};
use crate::kind::Kind;
use crate::memory::Share;

fn read(text: impl AsRef<[u8]>) -> Vec<Finding> {
    let mut tally = Tally::default();
    let window = Window::new(text.as_ref());
    let outcome = Reader::new(window, 0, Kinds::all(), Context::TEXT, &mut tally)
        .read()
        .unwrap();
    assert_eq!(outcome, 0);
    tally.findings()
}

fn sure(text: impl AsRef<[u8]>) -> Vec<String> {
    read(text)
        .iter()
        .filter(|finding| finding.certainty == Certainty::Sure)
        .map(|finding| {
            let place = match &finding.place {
                Place::Column {
                    table,
                    name,
                    number,
                } => {
                    format!(
                        "{}.{}.{number}",
                        table.as_deref().unwrap_or("-"),
                        name.as_deref().unwrap_or("-")
                    )
                }
                _ => "text".to_owned(),
            };
            format!(
                "{place} {} {} at {:?}",
                finding.kind.id(),
                finding.rows,
                finding.lines
            )
        })
        .collect()
}

/// Numbers of a range that is not given out.
fn numbers(count: usize) -> Vec<String> {
    (999_900_000_u32..)
        .map(|number| number.to_string())
        .filter(|number| crate::check::passes(Kind::NlBsn, number.as_bytes()))
        .take(count)
        .collect()
}

#[test]
fn a_dump_of_mysql_is_read_by_column() {
    let text = "-- MySQL dump 10.13\n\
CREATE TABLE `users` (\n  `id` int NOT NULL,\n  `name` varchar(9) DEFAULT 'a,b)',\n  `nr` char(9),\n  PRIMARY KEY (`id`)\n) COMMENT='x';\n\
INSERT INTO `users` VALUES (1,'O\\'Zork; (x)','999900055'),(2,NULL,'ada@made-up-mail.eu'),\n(3,'x',NULL);\n\
bsn=999900055\n";
    assert_eq!(
        sure(text),
        ["text nl-bsn 1 at [10]", "users.nr.3 email 1 at [8]"]
    );
}

#[test]
fn a_column_is_known_by_its_numbers() {
    let rows: Vec<String> = numbers(12)
        .iter()
        .map(|number| format!("(1,{number})"))
        .collect();
    let text = format!(
        "INSERT INTO shop.klant (id, extra) VALUES {};\n",
        rows.join(",")
    );
    assert_eq!(sure(text), ["klant.extra.2 nl-bsn 12 at [1]"]);
}

#[test]
fn a_dump_of_postgres_is_read_by_column() {
    let text = "COPY public.users (id, bsn, note) FROM stdin;\n1\t999900055\ta\\tb\n2\t\\N\tada@made-up-mail.eu\n\\.\n\nbsn 999900055\n";
    assert_eq!(
        sure(text),
        [
            "text nl-bsn 1 at [6]",
            "users.bsn.2 nl-bsn 1 at [2]",
            "users.note.3 email 1 at [3]"
        ]
    );
    let text = "INSERT INTO public.users VALUES (1, 'C:\\', 'ada@made-up-mail.eu');\n";
    assert_eq!(sure(text), ["users.-.3 email 1 at [1]"]);
}

#[test]
fn other_dialects_are_read_too() {
    let text = "INSERT [dbo].[Users] ([Id], [Bsn]) VALUES (1, N'999900055')\nGO\n\
INSERT [dbo].[Users] ([Id], [Bsn]) VALUES (2, N'999900055')\n";
    assert_eq!(sure(text), ["Users.Bsn.2 nl-bsn 2 at [1, 3]"]);
    let text = "INSERT INTO \"t\" (\"bsn\") VALUES (E'999900055\\''), (concat('x', '999900055')), (0x393939393030303739);\n";
    assert_eq!(sure(text), ["t.bsn.1 nl-bsn 3 at [1]"]);
}

#[test]
fn a_word_like_a_statement_loses_nothing() {
    for text in [
        "insert into the form bsn=999900055\n",
        "INSERT INTO a SELECT bsn 999900055\n",
        "copy to bsn 999900055\n",
        "Create table for bsn 999900055\n",
        "REPLACE bsn=999900055",
        "INSERT INTO a (bsn=999900055",
        "create table x (a int, -- bsn 999900055",
    ] {
        assert_eq!(sure(text), ["text nl-bsn 1 at [1]"], "{text}");
    }
}

#[test]
fn a_string_that_is_read_wrong_ends_at_the_next_statement() {
    let text = "INSERT INTO a VALUES ('it\\'s');\nINSERT INTO a (bsn) VALUES ('999900055');\n";
    assert_eq!(sure(text), ["a.bsn.1 nl-bsn 1 at [2]"]);
}

#[test]
fn a_file_with_columns_is_read_by_column() {
    let text = "id;BSN;opmerking\r\n1;999900055;\"a;\r\nb \"\"x\"\"\"\r\n2;999900055;ada@made-up-mail.eu\r\n";
    assert_eq!(
        sure(text),
        ["-.BSN.2 nl-bsn 2 at [2, 4]", "-.opmerking.3 email 1 at [4]"]
    );
}

#[test]
fn a_quote_without_an_end_loses_nothing() {
    let mut text = String::from("a,b\n1,2\n1,\"open\n");
    for _ in 0..30_000 {
        text.push_str("1,bsn 999900055\n");
    }
    let rows: u64 = read(&text).iter().map(|finding| finding.values).sum();
    assert_eq!(rows, 30_000);
}

#[test]
fn a_long_line_is_read_whole() {
    let mut text = String::from("[");
    for _ in 0..60_000 {
        text.push_str("{\"id\":1,\"bsn\":\"999900055\",\"x\":\"some more text\"},");
    }
    let findings = read(&text);
    assert_eq!((findings[0].values, findings[0].rows), (60_000, 1));
    assert_eq!(findings[0].character, 17);
}

#[test]
fn content_that_is_not_text_is_told() {
    let mut text = b"#!/bin/sh\nexit\n".to_vec();
    text.extend((0..40_000_u32).map(|at| (at * 7 % 251) as u8));
    let mut tally = Tally::default();
    let outcome = Reader::new(
        Window::new(&text[..]),
        0,
        Kinds::all(),
        Context::TEXT,
        &mut tally,
    )
    .read();
    assert!(outcome.unwrap() > 30_000);
}

/// As a spreadsheet writes empty cells next to each other.
#[test]
fn cells_that_are_written_once_keep_the_columns_right() {
    let empty = "<table:table-cell table:number-columns-repeated=\"3\"/>";
    let row = |value: &str| {
        format!(
            "<table:table-row>{empty}<table:table-cell office:value-type=\"string\"><text:p>{value}</text:p></table:table-cell></table:table-row>"
        )
    };
    let text = format!(
        "<table:table>{}{}</table:table>",
        row("BSN"),
        row("999900055")
    );
    let mut tally = Tally::default();
    let scope = Scope {
        kinds: Kinds::all(),
        context: Context::TEXT,
        tally: &mut tally,
    };
    read_document(text.as_bytes(), scope).unwrap();
    let findings = tally.findings();
    assert_eq!(findings[0].certainty, Certainty::Sure);
    assert!(
        matches!(&findings[0].place, Place::Column { number: 4, .. }),
        "{findings:?}"
    );
}

proptest::proptest! {
    #[test]
    fn no_table_is_too_strange(text in "(bsn|naam|999900055|ada@made-up-mail.eu|;|,|\\t|\"|\"\"|\\n|\\r\\n|\\n\\n|\\||-|\\+|=| |a|\u{e9}){0,60}") {
        let mut tally = Tally::default();
        let _ = Reader::new(text.as_bytes(), 0, Kinds::all(), Context::TEXT, &mut tally).read();
        tally.findings();
    }

    #[test]
    fn no_document_is_too_strange(text in "(<|>|</|/>|<w:tbl>|<w:tr>|<w:tc>|</w:tc>|</w:tr>|</w:tbl>|<w:t>|<w:p>|</w:p>|<row r=\"9\">|</row>|<c r=\"B2\" t=\"s\">|<c>|</c>|<v>|</v>|<!--|-->|<!\\[CDATA\\[|\\]\\]>|&#x|&amp;|;|1E9|0|BSN|999900055|\"|'|table:number-columns-repeated=\"99999999999\"|=){0,60}") {
        for is_sheet in [false, true] {
            let mut tally = Tally::default();
            let scope = Scope {
                kinds: Kinds::all(),
                context: Context::TEXT,
                tally: &mut tally,
            };
            let mut strings = Strings::read(text.as_bytes(), &Share::default()).unwrap();
            let result = if is_sheet {
                read_sheet(text.as_bytes(), &mut strings, scope)
            } else {
                read_document(text.as_bytes(), scope)
            };
            proptest::prop_assert_eq!(result.unwrap(), 0);
        }
    }

    #[test]
    fn no_statement_is_too_strange(text in "(INSERT INTO |COPY |CREATE TABLE |VALUES |FROM stdin;|a|1|`|'|\"|\\(|\\)|,|;|\\\\|\n|\t| |--|999900055){0,40}") {
        let mut tally = Tally::default();
        let window = Window::new(text.as_bytes());
        let _ = Reader::new(window, 0, Kinds::all(), Context::TEXT, &mut tally).read();
        tally.findings();
    }
}
