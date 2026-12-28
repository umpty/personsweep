//! Every byte is read as something or named as not read, however much of the file
//! is fine.

use std::io::Write;
use std::path::Path;
use std::process::Command;

use super::{Place, TABLE, found};

/// Eight rows with a mail address, an account and a number.
fn rows() -> String {
    "1;ada.kestrel@made-up-mail.eu;NL73TEST0000000123;999900055\r\n".repeat(8)
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn gzip(content: &[u8]) -> Vec<u8> {
    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    packed.write_all(content).expect("it is packed");
    packed.finish().expect("it is packed")
}

/// The reasons why something was not read, by its path.
fn unread(place: &Place, path: &str) -> Vec<(String, String)> {
    let run = place.run(&["scan", "--json", path]);
    let lines = run.of("not_read");
    assert_eq!(run.of("summary")[0]["complete"], lines.is_empty());
    assert!(lines.is_empty() || run.code != Some(0), "{}", run.out);
    let text = |line: &serde_json::Value, key: &str| {
        line[key].as_str().unwrap_or_default().replace('\\', "/")
    };
    lines
        .iter()
        .map(|line| (text(line, "path"), text(line, "reason")))
        .collect()
}

fn reason(path: &str, reason: &str) -> Vec<(String, String)> {
    vec![(path.to_owned(), reason.to_owned())]
}

#[test]
fn a_text_is_read_whatever_it_starts_with() {
    let place = Place::new();
    let text = rows();
    for start in [
        "Tariftyp;mail;iban;bsn\r\n",
        "Schaftyp;mail;iban;bsn\r\n",
        "Kort\0ftyp;mail;iban;bsn\r\n",
        "Bladftyp;mail;iban;bsn\r\n",
        "ORCID;mail;iban;bsn\r\n",
        "GIF89a;mail;iban;bsn\r\n",
        "070701 12:00:00 start\r\n",
        "x\r\r\n",
        "OTTO;mail;iban;bsn\r\n",
        "RIFFxxxxWAVE;mail\r\n",
    ] {
        place.write("a", format!("{start}{text}"));
        let run = place.run(&["scan", "--json", "a"]);
        let kinds: Vec<_> = run
            .of("finding")
            .iter()
            .map(|line| line["kind"].clone())
            .collect();
        assert!(
            kinds.contains(&"email".into()) && kinds.contains(&"iban".into()),
            "{start}: {}",
            run.out
        );
        assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{start}");
    }
    // How data starts that .NET wrote. Its text is read, and it is named.
    let mut content = b"\0\x01\0\0\0\xff\xff\xff\xff\x01\0\0\0\0\0\0\0".to_vec();
    content.extend((0..2000_u32).flat_map(|at| (at % 7).to_le_bytes()));
    content.extend_from_slice(text.as_bytes());
    place.write("a", content);
    assert_eq!(place.run(&["scan", "--json", "a"]).code, Some(1));
    assert_eq!(unread(&place, "a"), reason("a", "binary"));
}

/// As `Out-File -Append` of Windows PowerShell does to a log.
/// What Windows PowerShell writes with `-Encoding UTF32`.
#[test]
fn text_in_four_bytes_is_read() {
    let text =
        "2026-05-01 10:00:00 INFO bsn=999900055 mail=ada.kestrel@made-up-mail.eu\r\n".repeat(300);
    let little: Vec<u8> = std::iter::once(0xfeff_u32)
        .chain(text.chars().map(u32::from))
        .flat_map(u32::to_le_bytes)
        .collect();
    let big: Vec<u8> = std::iter::once(0xfeff_u32)
        .chain(text.chars().map(u32::from))
        .flat_map(u32::to_be_bytes)
        .collect();
    for (name, content) in [("little.log", little), ("big.log", big)] {
        let place = Place::new();
        place.write(name, content);
        let run = place.run(&["scan", "--json", name]);
        assert_eq!(
            found(&run),
            [
                format!("{name} | text | nl-bsn 300"),
                format!("{name} | text | email 300")
            ],
            "{name}"
        );
        assert_eq!(run.err, "", "{name}");
        assert_eq!(run.code, Some(1), "{name}");
    }
}

#[test]
fn text_in_two_bytes_behind_other_text_is_read() {
    let line = "2026-05-01 10:00:00 INFO request done\r\n";
    let more = "2026-05-01 10:00:00 INFO bsn=999900055 mail=ada.kestrel@made-up-mail.eu\r\n";
    for before in [1, 20, 600, 40_000] {
        let mut content = line.repeat(before).into_bytes();
        content.extend(wide(&more.repeat(300)));
        let place = Place::new();
        place.write("a.log", content);
        let run = place.run(&["scan", "--json", "a.log"]);
        assert_eq!(
            found(&run),
            ["a.log | text | nl-bsn 300", "a.log | text | email 300"],
            "{before}"
        );
        assert_eq!(run.err, "", "{before}");
    }
}

#[test]
fn a_part_that_is_not_text_is_told_however_large_the_file_is() {
    let noise: Vec<u8> = (0..4096_u32)
        .map(|at| at.wrapping_mul(2_654_435_761).to_be_bytes()[0])
        .collect();
    let packed = gzip(&noise);
    for lines in [100, 30_000, 200_000] {
        let mut content = "2026-05-01 10:00:00 INFO request done\n"
            .repeat(lines)
            .into_bytes();
        content.extend_from_slice(&packed);
        let place = Place::new();
        place.write("a.log", content);
        assert_eq!(
            unread(&place, "a.log"),
            reason("a.log", "text_ends"),
            "{lines}"
        );
    }
}

/// `Naam Zork 999900055` as large machines of IBM write it, without ends of lines.
#[test]
fn another_alphabet_of_letters_is_not_taken_for_text() {
    let line =
        b"\xd5\x81\x81\x94\x40\xe9\x96\x99\x92\x40\xf9\xf9\xf9\xf9\xf0\xf0\xf0\xf5\xf5\x40\x40\x40";
    let place = Place::new();
    place.write("a.dat", line.repeat(200));
    assert_eq!(unread(&place, "a.dat"), reason("a.dat", "binary"));
}

#[test]
fn an_archive_behind_another_one_is_told() {
    let archives = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cli/archives");
    let read = |name: &str| std::fs::read(archives.join(name)).expect("the file is read");
    let place = Place::new();
    place.write("a.zip", [read("stored.zip"), read("deflate.zip")].concat());
    assert_eq!(unread(&place, "a.zip"), reason("a.zip", "unlisted"));
    for name in [
        "stored.zip",
        "streamed.zip",
        "large.zip",
        "openpyxl.xlsx",
        "table.docx",
    ] {
        place.write(name, read(name));
        assert_eq!(unread(&place, name), [], "{name}");
    }
}

/// Remarks in an archive, the name that a file had before it was packed, and texts
/// of a spreadsheet whose row was removed.
#[test]
fn what_stands_next_to_the_content_is_read() {
    let archives = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cli/archives");
    let place = Place::new();
    let mut archive = std::fs::read(archives.join("stored.zip")).expect("the file is read");
    let remark = b"klant bsn 999900055";
    let length = archive.len();
    archive[length - 2] = u8::try_from(remark.len()).expect("it is short");
    archive.extend_from_slice(remark);
    place.write("a.zip", archive);
    assert_eq!(
        found(&place.run(&["scan", "--json", "a.zip"]))[0],
        "a.zip | text | nl-bsn 1"
    );

    let mut packed = flate2::GzBuilder::new()
        .filename("bsn 999900055.csv")
        .write(Vec::new(), flate2::Compression::fast());
    packed.write_all(b"nothing").expect("it is packed");
    place.write("a.gz", packed.finish().expect("it is packed"));
    assert_eq!(
        found(&place.run(&["scan", "--json", "a.gz"])),
        ["a.gz | name | nl-bsn 1"]
    );

    place.write(
        "a.xlsx",
        std::fs::read(archives.join("unused.xlsx")).expect("the file is read"),
    );
    let run = place.run(&["scan", "--json", "--possible", "a.xlsx"]);
    let unused = "a.xlsx!/xl/sharedStrings.xml | text | iban 1".to_owned();
    assert!(found(&run).contains(&unused), "{}", run.out);
}

/// Its files with rows do not have the names of the columns.
#[test]
fn an_archive_of_postgres_says_how_to_read_it() {
    let place = Place::with(&[
        ("toc.dat", "PGDMP\u{1}\u{10}\0\u{4}\u{8}"),
        ("3456.dat", "1\t999900055\n\\.\n\n\n"),
    ]);
    let made = Command::new("tar")
        .args(["-cf", "a.tar", "toc.dat", "3456.dat"])
        .current_dir(place.path(""))
        .status();
    assert!(made.expect("tar starts").success());
    let run = place.run(&["scan", "a.tar"]);
    assert_eq!(run.code, Some(3));
    assert!(
        run.err
            .contains("pg_restore -f - FILE | personsweep scan -\n    a.tar\n"),
        "{}",
        run.err
    );
}

fn git(place: &Place, arguments: &[&str]) {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=Zork",
            "-c",
            "user.email=zork@example.org",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.autocrlf=false",
            "-c",
            "protocol.file.allow=always",
        ])
        .args(arguments)
        .current_dir(place.path("repo"))
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("git starts");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn repository(files: &[(&str, &str)]) -> Place {
    let place = Place::with(files);
    git(&place, &["init", "--quiet"]);
    git(&place, &["add", "."]);
    git(&place, &["commit", "--quiet", "--message", "One"]);
    place
}

const POINTER: &str = "version https://git-lfs.github.com/spec/v1\noid sha256:4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393\nsize 12345\n";

#[test]
fn content_that_git_lfs_has_elsewhere_is_told() {
    let place = repository(&[("repo/klanten.csv", POINTER), ("repo/a", "x")]);
    assert_eq!(
        unread(&place, "repo"),
        [
            reason("repo/klanten.csv", "elsewhere"),
            reason("repo/klanten.csv", "elsewhere")
        ]
        .concat()
    );
    // Where the content is there it is read as a file.
    let id = &POINTER[54..118];
    place.write(
        &format!("repo/.git/lfs/objects/{}/{}/{id}", &id[..2], &id[2..4]),
        TABLE,
    );
    assert_eq!(unread(&place, "repo"), []);
    assert_eq!(found(&place.run(&["scan", "--json", "repo"])).len(), 2);
}

#[test]
fn a_submodule_that_is_not_here_is_told() {
    let place = repository(&[("repo/a", "x")]);
    git(
        &place,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            "160000,1234567812345678123456781234567812345678,inner",
        ],
    );
    git(&place, &["commit", "--quiet", "--message", "Two"]);
    assert_eq!(unread(&place, "repo"), reason("repo/inner", "elsewhere"));
}

#[test]
fn what_git_left_between_its_objects_is_told() {
    let place = repository(&[("repo/a", "x")]);
    assert_eq!(unread(&place, "repo"), []);
    place.write(
        "repo/.git/objects/pack/tmp_pack_x1B2c3",
        b"PACK\0\0\0\x02\0\0\0\x07\x9f\x0e",
    );
    place.write("repo/.git/objects/notes.txt", "bsn=999900055\n");
    let run = place.run(&["scan", "--json", "repo"]);
    assert_eq!(
        found(&run),
        ["repo/.git/objects/notes.txt | text | nl-bsn 1"]
    );
    assert_eq!(
        unread(&place, "repo"),
        reason("repo/.git/objects/pack/tmp_pack_x1B2c3", "format")
    );
}

#[test]
fn every_name_that_a_file_had_is_looked_at() {
    let place = repository(&[("repo/a.txt", "nothing")]);
    for (from, to) in [
        ("a.txt", "bsn-999900055.txt"),
        ("bsn-999900055.txt", "a.txt"),
    ] {
        git(&place, &["mv", from, to]);
        git(&place, &["commit", "--quiet", "--message", "Other name"]);
    }
    let run = place.run(&["scan", "--json", "repo"]);
    run.shows_nothing();
    assert_eq!(found(&run), ["repo/bsn-*********.txt | name | nl-bsn 1"]);
}

/// Directories have no content, and in an archive they are often not even listed.
#[test]
fn names_of_directories_are_looked_at() {
    let place = Place::with(&[
        ("dir/klant bsn 999900055/x/a.txt", "x"),
        ("dir/klant bsn 999900055/b.txt", "x"),
    ]);
    let run = place.run(&["scan", "--json", "dir"]);
    assert_eq!(found(&run), ["dir/klant bsn ********* | name | nl-bsn 1"]);
    let made = Command::new("tar")
        .args([
            "-cf",
            "a.tar",
            "dir/klant bsn 999900055/x/a.txt",
            "dir/klant bsn 999900055/b.txt",
        ])
        .current_dir(place.path(""))
        .status();
    assert!(made.expect("tar starts").success());
    let run = place.run(&["scan", "--json", "a.tar"]);
    run.shows_nothing();
    assert_eq!(
        found(&run),
        ["a.tar!/dir/klant bsn ********* | name | nl-bsn 1"]
    );
}
