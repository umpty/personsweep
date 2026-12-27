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

#[test]
fn a_tar_archive_that_lies_is_named() {
    let header = |name: &str, kind: u8, size: &str| {
        let mut block = vec![0; 512];
        block[..name.len()].copy_from_slice(name.as_bytes());
        block[124..124 + size.len()].copy_from_slice(size.as_bytes());
        block[156] = kind;
        block[148..156].copy_from_slice(b"        ");
        let sum: u32 = block.iter().map(|byte| u32::from(*byte)).sum();
        block[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        block
    };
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
