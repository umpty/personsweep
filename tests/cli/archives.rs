//! Files that the real programs made: gzip, bzip2, xz, zstd, zip, 7z and tar.

use std::path::Path;

use super::{Place, Run, found};

fn scan(name: &str) -> Run {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cli/archives");
    let place = Place::new();
    std::fs::copy(path.join(name), place.path(name)).expect("the file is copied");
    let run = place.run(&["scan", "--json", name]);
    run.shows_nothing();
    run
}

fn rows(name: &str, inside: &str, count: u32) {
    let run = scan(name);
    let expected = [("column 2 (bsn)", "nl-bsn"), ("column 3 (email)", "email")]
        .map(|(place, kind)| format!("{name}{inside} | {place} | {kind} {count}"));
    assert_eq!(found(&run), expected, "{name}");
    assert_eq!(run.of("not_read").len(), 0, "{name}");
    assert_eq!(run.code, Some(1), "{name}");
}

#[test]
fn compressed_files_are_read() {
    for name in [
        "gzip.csv.gz",
        "bzip2.csv.bz2",
        "xz.csv.xz",
        "zstd.csv.zst",
        "padded.csv.gz",
    ] {
        rows(name, "", 2);
    }
}

#[test]
fn all_parts_of_a_file_that_was_appended_to_are_read() {
    for name in [
        "twice.csv.gz",
        "twice.csv.bz2",
        "twice.csv.xz",
        "twice.csv.zst",
    ] {
        rows(name, "", 4);
    }
    let run = scan("twice.tar");
    assert_eq!((found(&run).len(), run.of("not_read").len()), (4, 0));
}

#[test]
fn zip_archives_are_read() {
    for name in [
        "stored.zip",
        "deflate.zip",
        "bzip2.zip",
        "lzma.zip",
        "large.zip",
        "comment.zip",
    ] {
        rows(name, "!/users.csv", 2);
    }
    rows("streamed.zip", "!/-", 2);
    rows("nested.zip", "!/in2.tgz!/in1.zip!/users.csv", 2);
}

#[test]
fn a_name_that_is_twice_in_a_zip_archive_is_read_twice() {
    let run = scan("twonames.zip");
    assert_eq!(found(&run).len(), 2);
    assert_eq!(run.of("summary")[0]["files"], 2);
}

#[test]
fn tar_archives_are_read_in_every_format() {
    for name in ["v7.tar", "tar.tgz"] {
        rows(name, "!/users.csv", 2);
    }
    for name in ["ustar.tar", "gnu.tar", "pax.tar"] {
        let found = found(&scan(name));
        assert_eq!(found.len(), 4, "{name}");
        let long = format!("{name}!/{}/{}/users.csv |", "d".repeat(80), "e".repeat(90));
        assert!(found[2].starts_with(&long), "{}", found[2]);
    }
    for name in ["sparse-gnu.tar", "sparse-pax.tar"] {
        rows(name, "!/hole.csv", 2);
    }
}

#[test]
fn what_cannot_be_read_is_named() {
    for (name, path, reason) in [
        ("encrypted.zip", "encrypted.zip!/users.csv", "encrypted"),
        ("aes.zip", "aes.zip!/users.csv", "encrypted"),
        ("gpg.csv.gpg", "gpg.csv.gpg", "format"),
        ("seven.7z", "seven.7z", "format"),
        ("ppmd.zip", "ppmd.zip!/users.csv", "format"),
        ("deflate64.zip", "deflate64.zip!/users.csv", "format"),
        ("window.csv.zst", "window.csv.zst", "too_large"),
        ("old.csv.lzma", "old.csv.lzma", "binary"),
        ("prefix.zip.bin", "prefix.zip.bin", "binary"),
        ("cut.zip", "cut.zip", "damaged"),
        ("deep.gz", "deep.gz", "too_deep"),
    ] {
        let run = scan(name);
        let unread = run.of("not_read");
        assert_eq!(unread.len(), 1, "{name}");
        assert_eq!(
            (&unread[0]["path"], &unread[0]["reason"]),
            (&path.into(), &reason.into())
        );
        // Of the archive with something in front of it the loose text is read.
        let expected = if name == "prefix.zip.bin" { 1 } else { 3 };
        assert_eq!(run.code, Some(expected), "{name}");
        assert_eq!(run.of("summary")[0]["complete"], false);
        assert!(run.err.contains(path), "{name}: {}", run.err);
    }
}

#[test]
fn what_comes_before_the_damage_is_read() {
    for (name, findings) in [("junk.csv.gz", 2), ("cut.csv.gz", 1), ("cut.tar", 1)] {
        let run = scan(name);
        assert_eq!(found(&run).len(), findings, "{name}");
        assert_eq!(run.of("not_read")[0]["reason"], "damaged", "{name}");
        assert_eq!(run.code, Some(1), "{name}");
    }
}

#[test]
fn a_file_that_unpacks_to_too_much_is_stopped() {
    let place = Place::new();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cli/archives/zeros.gz.gz");
    std::fs::copy(path, place.path("zeros.gz.gz")).expect("the file is copied");
    let run = place.run(&["scan", "--json", "--max-unpacked", "50M", "zeros.gz.gz"]);
    assert_eq!(run.of("not_read")[0]["reason"], "too_much");
    assert_eq!(run.code, Some(3));
}

/// Each block of bzip2 has a sum, and the end has one of all blocks together. Only
/// that one tells that a whole block is gone.
#[test]
fn the_sum_of_a_whole_bzip2_file_is_checked() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cli/archives");
    let place = Place::new();
    for name in ["bzip2.csv.bz2", "large.csv.bz2"] {
        let mut content = std::fs::read(directory.join(name)).expect("the file is read");
        let at = content.len() - 3;
        content[at] ^= 1;
        place.write(name, content);
        let run = place.run(&["scan", "--json", name]);
        assert_eq!(run.of("not_read")[0]["reason"], "damaged", "{name}");
        assert!(!run.of("finding").is_empty(), "{name}");
    }
}

/// Every byte of an archive changed or cut off: never a crash, and what is lost
/// is always told.
#[test]
fn a_damaged_archive_never_counts_as_read() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cli/archives");
    let place = Place::new();
    for name in [
        "deflate.zip",
        "gzip.csv.gz",
        "xz.csv.xz",
        "zstd.csv.zst",
        "bzip2.csv.bz2",
    ] {
        let whole = std::fs::read(directory.join(name)).expect("the file is read");
        for at in 0..whole.len() {
            place.write(&format!("{name}/cut-{at}"), &whole[..at]);
            let mut changed = whole.clone();
            changed[at] ^= 0x10;
            place.write(&format!("{name}/changed-{at}"), changed);
        }
    }
    let run = place.run(&["scan", "--json", "."]);
    run.shows_nothing();
    assert_eq!(run.code, Some(1));
    let path = |line: &serde_json::Value| line["path"].to_string().replace("\\\\", "/");
    let mut complete = std::collections::HashMap::new();
    for line in run.of("finding") {
        *complete.entry(path(&line)).or_insert(0) += line["values"].as_u64().unwrap_or(0);
    }
    let is_of = |path: &str, name: &str| {
        path.contains(&format!("{name}\"")) || path.contains(&format!("{name}!"))
    };
    let unread: Vec<String> = run.of("not_read").iter().map(path).collect();
    let silent: Vec<String> = place
        .names()
        .into_iter()
        .filter(|name| !unread.iter().any(|path| path.contains(name.as_str())))
        .filter(|name| {
            !complete
                .iter()
                .any(|(path, values)| is_of(path, name) && *values == 4)
        })
        .collect();
    // The first bytes alone say nothing about a format, so this is an empty or a short text.
    let expected = |name: &String| {
        let at: usize = name
            .rsplit('-')
            .next()
            .and_then(|at| at.parse().ok())
            .unwrap_or(usize::MAX);
        name.contains("cut-") && at < 10
    };
    let wrong: Vec<&String> = silent.iter().filter(|name| !expected(name)).collect();
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// Blocks of every size, long runs and all letters, as the real program packs
/// them. The sum in the file is that of all content, so what is read is right
/// when nothing is told.
#[test]
fn large_bzip2_files_are_read_whole() {
    let run = scan("large.csv.bz2");
    assert_eq!(found(&run), ["large.csv.bz2 | text | nl-bsn 2"]);
    assert_eq!(run.of("not_read").len(), 0);
    assert_eq!(
        run.of("finding")[0]["lines"],
        serde_json::json!([1, 30_002])
    );
}

/// Made by python-docx and openpyxl. The account in the letter is written in
/// several pieces, because one of them is in another style.
#[test]
fn documents_are_read() {
    let run = scan("letter.docx");
    let text = "letter.docx!/word/document.xml | text";
    assert_eq!(
        found(&run),
        [format!("{text} | nl-bsn 1"), format!("{text} | iban 1")]
    );
    let run = scan("numeric.xlsx");
    let found = found(&run);
    assert_eq!(
        found,
        [
            "numeric.xlsx!/xl/worksheets/sheet1.xml | column 2 (BSN) | nl-bsn 30",
            "numeric.xlsx!/xl/worksheets/sheet1.xml | column 3 (mail) | email 30"
        ]
    );
}
