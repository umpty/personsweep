//! Input that is made to take the program down.

use std::io::Write;
use std::time::{Duration, Instant};

use super::Place;

fn time(content: &[u8]) -> Duration {
    let place = Place::new();
    place.write("file", content);
    let start = Instant::now();
    let run = place.run(&["scan", "--possible", "--json", "file"]);
    assert!(matches!(run.code, Some(0 | 1 | 3)), "{}", run.err);
    start.elapsed()
}

/// Eight times as much takes about eight times as long. What grows with the
/// square takes sixty-four times as long. Other work on the machine only ever makes
/// a run longer, so the shortest of a few counts.
#[test]
fn no_text_takes_more_than_its_length() {
    for pattern in [
        "1.1.1.1.",
        "1 ",
        "@",
        "a@a.",
        "a@a.nl",
        "+1 ",
        "%40",
        "%",
        "1-",
        "'",
        "\"",
        "\",",
        "(",
        "INSERT INTO a VALUES (",
        "INSERT INTO a VALUES ('\\",
        "INSERT INTO a (",
        "INSERT INTO a\n",
        "INSERT INTO a (b,\n",
        "INSERT /*\n",
        "INSERT -- \n",
        "INSERT a(\",\n",
        "INSERT INTO a VALUES\n",
        "INSERT INTO a VALUES ('\\'\n",
        "COPY a\n",
        "COPY a (b,\n",
        "CREATE TABLE a\n",
        "CREATE TABLE a (\n",
        "CREATE TABLE a (b int, --\n",
        "CREATE TABLE a (b int);\n",
        "a;b\n1;\"\n",
        "bsn\n",
        "+----\n| a |\n",
        "X-1234567-",
        "RSS MRA ",
        "06-",
        "msgid=<a@a.nl>",
        "COPY a FROM stdin;\n",
        "CREATE TABLE a (",
        "NL73 ",
        "NL73TEST",
        "4111 ",
        "&nbsp;",
        "a,",
        "\"\"",
        "bsn=9 ",
        "--",
    ] {
        let small = pattern.repeat(100_000 / pattern.len());
        let large = pattern.repeat(800_000 / pattern.len());
        let shortest = |text: &str| (0..3).map(|_| time(text.as_bytes())).min();
        let (small, large) = (
            shortest(&small),
            time(large.as_bytes()).min(time(large.as_bytes())),
        );
        let most = small.unwrap_or_default() * 32 + Duration::from_secs(2);
        assert!(large < most, "{pattern}: {small:?} and {large:?}");
    }
}

/// The longest names that tar and zip can have, made of what is looked for.
#[test]
fn no_name_takes_more_than_its_length() {
    let place = Place::new();
    for pattern in ["a@", "a/", "9/", "NL73", "%40", "1 ", "06-"] {
        let name = pattern.repeat(60_000 / pattern.len());
        place.write("a.zip", zip(&name, b"bsn 999900055"));
        let start = Instant::now();
        let run = place.run(&["scan", "--possible", "--json", "a.zip"]);
        assert_eq!(run.code, Some(1), "{pattern} {}", run.err);
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{pattern} {:?}",
            start.elapsed()
        );
    }
    let name = "a/".repeat(500_000);
    let size = format!("{:011o}", name.len());
    let padding = vec![0; 512 - name.len() % 512];
    let file = header("a", b'0', "0");
    place.write(
        "a.tar",
        [header("@", b'L', &size), name.into_bytes(), padding, file].concat(),
    );
    let start = Instant::now();
    assert_eq!(place.run(&["scan", "a.tar"]).code, Some(0));
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "{:?}",
        start.elapsed()
    );
}

fn zip(name: &str, content: &[u8]) -> Vec<u8> {
    let mut packed = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    packed.write_all(content).expect("it is packed");
    let packed = packed.finish().expect("it is packed");
    let mut sum = flate2::Crc::new();
    sum.update(content);
    let size = |bytes: &[u8]| {
        u32::try_from(bytes.len())
            .expect("it is small")
            .to_le_bytes()
    };
    let length = u16::try_from(name.len())
        .expect("it is short")
        .to_le_bytes();
    let mut about = vec![20, 0, 0, 0, 8, 0, 0, 0, 0, 0];
    about.extend(sum.sum().to_le_bytes());
    about.extend(size(&packed));
    about.extend(size(content));
    about.extend(length);
    about.extend([0, 0]);
    let mut archive = [b"PK\x03\x04", &about[..], name.as_bytes(), &packed].concat();
    let start = archive.len();
    archive.extend([b"PK\x01\x02\x14\0", &about[..], &[0; 14], name.as_bytes()].concat());
    let list = u32::try_from(archive.len() - start)
        .expect("it is small")
        .to_le_bytes();
    let start = u32::try_from(start).expect("it is small").to_le_bytes();
    archive.extend(
        [
            &b"PK\x05\x06\0\0\0\0\x01\0\x01\0"[..],
            &list,
            &start,
            &[0, 0],
        ]
        .concat(),
    );
    archive
}

/// Zip archives inside each other have to be held in memory, and here each is as
/// large as they can be. Many at once share one limit. Other systems count memory
/// that was given back as well, so this is only measured on Linux.
#[cfg(target_os = "linux")]
#[test]
fn many_files_together_have_one_limit_of_memory() {
    if !std::path::Path::new("/usr/bin/time").exists() {
        assert!(std::env::var_os("CI").is_none(), "time is not installed");
        return;
    }
    let inner = zip("c.csv", &vec![0; 200 << 20]);
    let place = Place::new();
    let mut large = vec![0; 150 << 20];
    large[..inner.len()].copy_from_slice(&inner);
    let twice = zip("a.zip", &zip("b.zip", &large));
    for number in 0..12 {
        place.write(&format!("{number}.zip"), &twice);
    }
    let output = std::process::Command::new("/usr/bin/time")
        .args([
            "-f",
            "%M",
            env!("CARGO_BIN_EXE_personsweep"),
            "scan",
            "--quiet",
            "--threads",
            "12",
            ".",
        ])
        .current_dir(place.path(""))
        .output()
        .expect("time starts");
    let text = String::from_utf8_lossy(&output.stderr);
    let last = text.lines().last().expect("the memory");
    let kilobytes: u64 = last.parse().expect("a number");
    assert!(kilobytes < 800 << 10, "{kilobytes} KB");
}

/// A zip archive with entries that are not packed, so that it is as large as what
/// is in it.
#[cfg(target_os = "linux")]
fn stored(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let number = |value: usize| u32::try_from(value).expect("it is small").to_le_bytes();
    let (mut archive, mut list) = (Vec::new(), Vec::new());
    for (name, content) in entries {
        let mut sum = flate2::Crc::new();
        sum.update(content);
        let mut about = vec![10, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        about.extend(sum.sum().to_le_bytes());
        about.extend(number(content.len()));
        about.extend(number(content.len()));
        about.extend(u16::try_from(name.len()).expect("short").to_le_bytes());
        about.extend([0, 0]);
        list.extend(
            [
                b"PK\x01\x02\x0a\0",
                &about[..],
                &[0; 10],
                &number(archive.len()),
            ]
            .concat(),
        );
        list.extend(name.as_bytes());
        archive.extend([b"PK\x03\x04", &about[..], name.as_bytes(), content].concat());
    }
    let start = archive.len();
    archive.extend(&list);
    let count = u16::try_from(entries.len()).expect("few").to_le_bytes();
    archive.extend(b"PK\x05\x06\0\0\0\0");
    archive.extend(
        [
            &count[..],
            &count,
            &number(list.len()),
            &number(start),
            &[0, 0],
        ]
        .concat(),
    );
    archive
}

/// Each level holds an archive that is as large as it is allowed to be, inside
/// one that is small, and the next one is inside that. Held all at once they take
/// more than the limit, and a few files together take more still.
#[cfg(target_os = "linux")]
#[test]
fn archives_inside_archives_keep_to_one_limit_of_memory() {
    if !std::path::Path::new("/usr/bin/time").exists() {
        assert!(std::env::var_os("CI").is_none(), "time is not installed");
        return;
    }
    let mut inner = stored(&[("a.txt", b"nothing to find\n")]);
    for _ in 0..6 {
        let large = stored(&[("pad", &vec![0; 64 << 20]), ("a.zip", &inner)]);
        inner = zip("a.zip", &large);
    }
    let place = Place::new();
    for number in 0..6 {
        place.write(&format!("{number}.zip"), &inner);
    }
    let output = std::process::Command::new("/usr/bin/time")
        .args([
            "-f",
            "%M",
            env!("CARGO_BIN_EXE_personsweep"),
            "scan",
            "--quiet",
            "--threads",
            "6",
            ".",
        ])
        .current_dir(place.path(""))
        .output()
        .expect("time starts");
    let text = String::from_utf8_lossy(&output.stderr);
    let last = text.lines().last().expect("the memory");
    let kilobytes: u64 = last.parse().expect("a number");
    assert!(kilobytes < 600 << 10, "{kilobytes} KB");
}

/// Zeros in gzip, a thousand times smaller than what comes out.
#[test]
fn a_bomb_is_stopped() {
    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    packed
        .write_all(&vec![0; 64 << 20])
        .expect("zeros are packed");
    let mut twice = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    twice
        .write_all(&packed.finish().expect("it is packed"))
        .expect("it is packed again");
    let place = Place::new();
    place.write("bomb.gz", twice.finish().expect("it is packed"));
    let run = place.run(&["scan", "--json", "--max-unpacked", "10M", "bomb.gz"]);
    assert_eq!(run.of("not_read")[0]["reason"], "too_much");
    assert_eq!(run.code, Some(3));
}

fn header(name: &str, kind: u8, size: &str) -> Vec<u8> {
    let mut block = vec![0; 512];
    block[..name.len()].copy_from_slice(name.as_bytes());
    block[124..124 + size.len()].copy_from_slice(size.as_bytes());
    block[156] = kind;
    block[148..156].copy_from_slice(b"        ");
    let sum: u32 = block.iter().map(|byte| u32::from(*byte)).sum();
    block[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    block
}

#[test]
fn a_tar_archive_that_lies_is_named() {
    for (kind, size) in [
        (b'0', "77777777777"),
        (b'x', "77777777777"),
        (b'L', "00000001000"),
        (b'S', "00000000010"),
        (b'0', "9"),
    ] {
        let place = Place::new();
        place.write(
            "a.tar",
            [header("first", b'0', "0"), header("a", kind, size)].concat(),
        );
        let run = place.run(&["scan", "--json", "a.tar"]);
        assert_eq!(run.of("not_read").len(), 1, "{kind} {size}: {}", run.out);
        assert_eq!(run.code, Some(3));
    }
}
