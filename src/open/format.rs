//! Tells from the first bytes what a file is. A few of them can be the start of
//! any text as well, so a format is known by more than its mark.

use super::tar;
use crate::text::is_text;

/// How many bytes of the start are needed.
pub(super) const SAMPLE: usize = 8 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    /// Text, or something that is not known, of which the loose text is read. Up to
    /// this place the format has numbers of its own.
    Text(u64),
    Gzip,
    Bzip2,
    Xz,
    Zstd,
    Zip,
    Tar,
    /// Something with text in it that is not read, and what to do instead.
    Closed(&'static str),
    /// Nothing that has text to read, such as a picture.
    Media(&'static str),
}

/// The advice for a dump whose rows do not have the names of their columns.
pub(super) const POSTGRES: &str =
    "a PostgreSQL dump in its own format. This reads it: pg_restore -f - FILE | personsweep scan -";

pub(super) const OBJECTS: &str =
    "the objects of a Git repository. Scan the repository itself, unpacked";

/// Whether the path inside an archive is that of a loose object of Git.
pub(super) fn is_loose_object(path: &[u8]) -> bool {
    let mut parts = path.rsplit(|byte| *byte == b'/');
    let (Some(file), Some(directory), Some(objects)) = (parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let is_hex = |bytes: &[u8]| bytes.iter().all(u8::is_ascii_hexdigit);
    objects == b"objects"
        && directory.len() == 2
        && matches!(file.len(), 38 | 62)
        && is_hex(directory)
        && is_hex(file)
}

const CLOSED: &[(&[u8], &str)] = &[
    (
        b"SQLite format 3\0",
        "a SQLite database. This reads it: sqlite3 FILE .dump | personsweep scan -",
    ),
    (b"PGDMP", POSTGRES),
    (
        b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1",
        "an old document of Office or a mail of Outlook",
    ),
    (b"7z\xbc\xaf\x27\x1c", "a 7z archive"),
    (b"Rar!\x1a\x07", "a RAR archive"),
    (b"MSCF\0\0\0\0", "a CAB archive"),
    (b"\xed\xab\xee\xdb", "an RPM package"),
    (b"xar!", "an xar archive"),
    (b"hsqs", "a SquashFS image"),
    (b"\x04\x22\x4d\x18", "compressed with lz4"),
    (b"LZIP", "compressed with lzip"),
    (b"\x89LZO\0", "compressed with lzop"),
    (b"\x1f\x9d", "compressed with compress"),
    (b"\x1f\xa0", "compressed with compress"),
    (b"PAR1", "a Parquet file"),
    (b"Obj\x01", "an Avro file"),
    (b"ORC", "an ORC file"),
    (b"\x89HDF\r\n\x1a\n", "an HDF5 file"),
    (b"\0\x01\0\0Standard ", "an Access database"),
    (b"!BDN", "a mailbox of Outlook"),
    (
        b"PACK\0\0\0",
        "the objects of a Git repository. Scan the repository itself, unpacked",
    ),
    (
        b"\xfftOc",
        "the objects of a Git repository. Scan the repository itself, unpacked",
    ),
    (
        b"MIDX",
        "the objects of a Git repository. Scan the repository itself, unpacked",
    ),
    (b"REDIS0", "a dump of Redis"),
    (b"QFI\xfb", "the disk of a virtual machine"),
    (b"KDMV", "the disk of a virtual machine"),
    (b"conectix", "the disk of a virtual machine"),
    (b"vhdxfile", "the disk of a virtual machine"),
    (b"LUKS\xba\xbe", "encrypted"),
    (b"Salted__", "encrypted"),
    (b"\x8c\x0d\x04", "encrypted"),
    (b"\x85\x01\x0c\x03", "encrypted"),
    (b"\x85\x02\x0c\x03", "encrypted"),
    (b"\x84\x5e\x03", "encrypted"),
    (b"bplist00", "a property list of macOS"),
];

impl Format {
    pub(super) fn of(sample: &[u8]) -> Self {
        match sample {
            [0x1f, 0x8b, 8, ..] => return Self::Gzip,
            [b'B', b'Z', b'h', b'1'..=b'9', rest @ ..]
                if rest.starts_with(b"1AY&SY") || rest.starts_with(b"\x17\x72\x45\x38\x50\x90") =>
            {
                return Self::Bzip2;
            }
            [0xfd, b'7', b'z', b'X', b'Z', 0, ..] => return Self::Xz,
            [0x28, 0xb5, 0x2f, 0xfd, ..] | [0x50..=0x5f, 0x2a, 0x4d, 0x18, ..] => {
                return Self::Zstd;
            }
            [b'P', b'K', 3, 4, ..] | [b'P', b'K', 5, 6, ..] | [b'P', b'K', 7, 8, ..] => {
                return Self::Zip;
            }
            _ => {}
        }
        if tar::is_header(sample) {
            return Self::Tar;
        }
        let what = written(sample).or_else(|| closed(sample, true));
        if let Some(what) = what {
            return Self::Closed(what);
        }
        if let Some(what) = media(sample) {
            return Self::Media(what);
        }
        match closed(sample, false).filter(|_| !is_text(sample)) {
            Some(what) => Self::Closed(what),
            None => Self::Text(translations(sample).unwrap_or(0)),
        }
    }
}

/// A closed format by its mark. One of plain letters is only clear when there are
/// signs behind it that no text has.
fn closed(sample: &[u8], is_clear: bool) -> Option<&'static str> {
    let is_control = |byte: &u8| matches!(byte, 0..=8 | 14..=31);
    let is_sure = |mark: &[u8]| {
        mark.len() >= 3 && mark.iter().any(is_control)
            || sample[mark.len()..].iter().take(8).any(is_control)
    };
    let mut known = CLOSED.iter().filter(|(mark, _)| sample.starts_with(mark));
    known
        .find(|(mark, _)| !is_clear || is_sure(mark))
        .map(|(_, what)| *what)
}

/// Closed formats that start with a line of text, by the form of that line.
fn written(sample: &[u8]) -> Option<&'static str> {
    let has = |mark: &[u8], next: fn(&u8) -> bool, count: usize| {
        let rest = sample.strip_prefix(mark).and_then(|rest| rest.get(..count));
        rest.is_some_and(|rest| rest.iter().all(next))
    };
    let is_octal = |byte: &u8| matches!(byte, b'0'..=b'7');
    if has(b"%PDF-", u8::is_ascii_digit, 1) {
        Some("a PDF")
    } else if sample.starts_with(b"!<arch>\n") && sample.get(66..68).is_none_or(|end| end == b"`\n")
    {
        Some("an ar archive or a Debian package")
    } else if has(b"070701", u8::is_ascii_hexdigit, 104)
        || has(b"070702", u8::is_ascii_hexdigit, 104)
        || has(b"070707", is_octal, 70)
    {
        Some("a cpio archive")
    } else if sample.starts_with(b"age-encryption.org/v1\n")
        || sample.starts_with(b"-----BEGIN AGE ENCRYPTED FILE-----")
        || sample.starts_with(b"-----BEGIN PGP MESSAGE-----")
        || has(b"$ANSIBLE_VAULT;", u8::is_ascii_digit, 1)
    {
        Some("encrypted")
    } else {
        None
    }
}

fn u16_be(sample: &[u8], at: usize) -> Option<usize> {
    sample
        .get(at..at + 2)
        .map(|bytes| usize::from(bytes[0]) << 8 | usize::from(bytes[1]))
}

fn u16_le(sample: &[u8], at: usize) -> Option<usize> {
    sample
        .get(at..at + 2)
        .map(|bytes| usize::from(bytes[1]) << 8 | usize::from(bytes[0]))
}

fn u32_le(sample: &[u8], at: usize) -> Option<usize> {
    Some(u16_le(sample, at)? | u16_le(sample, at + 2)? << 16)
}

fn u32_be(sample: &[u8], at: usize) -> Option<usize> {
    Some(u16_be(sample, at)? << 16 | u16_be(sample, at + 2)?)
}

/// Pictures and the like. They are passed by with nothing but a count, so the
/// structure behind the mark has to be right too.
fn media(sample: &[u8]) -> Option<&'static str> {
    if is_picture(sample) {
        Some("picture")
    } else if is_sound(sample) {
        Some("sound")
    } else if is_film(sample) {
        Some("film")
    } else if is_font(sample) {
        Some("font")
    } else if is_program(sample) {
        Some("program")
    } else if sample.starts_with(b"\0\0\0\x01Bud1\0")
        || sample.starts_with(b"\0\x05\x16\x07\0\x02\0\0")
    {
        Some("Finder file")
    } else {
        None
    }
}

fn is_picture(sample: &[u8]) -> bool {
    match sample {
        [0xff, 0xd8, 0xff, 0xc0..=0xfe, ..] => u16_be(sample, 4).is_some_and(|length| {
            length >= 2 && sample.get(4 + length).is_none_or(|next| *next == 0xff)
        }),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => {
            let is_size = |at| u16_le(sample, at).is_some_and(|size| (1..=1 << 14).contains(&size));
            is_size(6) && is_size(8) && sample.get(12) == Some(&0)
        }
        [b'I', b'I', b'*', 0, ..] => {
            u32_le(sample, 4).is_some_and(|first| (8..1 << 31).contains(&first))
        }
        [
            b'B',
            b'M',
            _,
            _,
            _,
            _,
            0,
            0,
            0,
            0,
            _,
            _,
            0,
            0,
            12 | 40 | 56 | 64 | 108 | 124,
            0,
            0,
            0,
            ..,
        ] => true,
        [b'M', b'M', 0, b'*', ..] => {
            u32_be(sample, 4).is_some_and(|first| (8..1 << 31).contains(&first))
        }
        // The first image starts right behind the list of them.
        [0, 0, 1 | 2, 0, count @ 1..=64, 0, ..] => {
            u32_le(sample, 18) == Some(6 + 16 * usize::from(*count))
        }
        [b'R', b'I', b'F', b'F', _, _, _, _, rest @ ..] => rest.starts_with(b"WEBPVP8"),
        _ => {
            sample.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR")
                || sample.starts_with(b"8BPS\0\x01\0\0\0\0\0\0")
                || sample.starts_with(b"\0\0\0\x0cjP  \r\n\x87\n")
        }
    }
}

fn is_sound(sample: &[u8]) -> bool {
    match sample {
        [b'I', b'D', b'3', 2..=4, 0..=15, _, size @ ..] => {
            size.len() >= 4 && size[..4].iter().all(|byte| *byte < 0x80) && size[0] < 16
        }
        [b'R', b'I', b'F', b'F', _, _, _, _, rest @ ..] => rest.starts_with(b"WAVEfmt "),
        [0xff, 0xf2 | 0xf3 | 0xfa | 0xfb, ..] => {
            let next = frame(sample).and_then(|length| sample.get(length..length + 2));
            next == Some(&sample[..2])
        }
        _ => sample.starts_with(b"fLaC\0\0\0\x22") || sample.starts_with(b"OggS\0"),
    }
}

/// The length of a frame of MP3.
fn frame(header: &[u8]) -> Option<usize> {
    const NEW: [usize; 16] = [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
    ];
    const OLD: [usize; 16] = [
        0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
    ];
    const RATES: [usize; 3] = [44_100, 48_000, 32_000];
    let third = usize::from(*header.get(2)?);
    let is_new = header[1] & 8 != 0;
    let (speeds, size, slower) = if is_new {
        (NEW, 144_000, 1)
    } else {
        (OLD, 72_000, 2)
    };
    let rate = RATES.get(third >> 2 & 3)? / slower;
    let speed = Some(speeds[third >> 4]).filter(|speed| *speed > 0)?;
    Some(size * speed / rate + (third >> 1 & 1))
}

fn is_film(sample: &[u8]) -> bool {
    match sample {
        [0, 0, _, size, b'f', b't', b'y', b'p', brand @ ..] => {
            size % 4 == 0
                && brand.len() >= 4
                && brand[..4].iter().all(|byte| (b' '..=b'~').contains(byte))
        }
        [b'R', b'I', b'F', b'F', _, _, _, _, rest @ ..] => rest.starts_with(b"AVI LIST"),
        [0x1a, 0x45, 0xdf, 0xa3, rest @ ..] => {
            let rest = &rest[..rest.len().min(64)];
            let has = |name: &[u8]| memchr::memmem::find(rest, name).is_some();
            has(b"webm") || has(b"matroska")
        }
        [0, 0, 1, 0xba, next, ..] => next & 0xc0 == 0x40 || next & 0xf0 == 0x20,
        _ => false,
    }
}

fn is_font(sample: &[u8]) -> bool {
    const OLD: &[u8] = &[0, 1, 0, 0];
    let is_kind = |kind: &[u8]| {
        kind.starts_with(OLD) || kind.starts_with(b"OTTO") || kind.starts_with(b"true")
    };
    match sample {
        [b'w', b'O', b'F', b'F' | b'2', kind @ ..] => is_kind(kind),
        [b't', b't', b'c', b'f', 0, 1 | 2, 0, 0, ..] => true,
        _ if is_kind(sample) => {
            // The list of its tables says twice how long it is.
            let count = u16_be(sample, 4).filter(|count| (1..=128).contains(count));
            count.is_some_and(|count| u16_be(sample, 6) == Some(16 << count.ilog2()))
        }
        _ => false,
    }
}

fn is_program(sample: &[u8]) -> bool {
    match sample {
        [0x7f, b'E', b'L', b'F', 1 | 2, 1 | 2, 1, ..]
        | [0xce | 0xcf, 0xfa, 0xed, 0xfe, _, 0, 0, 0 | 1, ..] => true,
        [b'M', b'Z', ..] => {
            let start = u32_le(sample, 60).filter(|start| (64..1 << 20).contains(start));
            start.is_some_and(|start| {
                sample
                    .get(start..start + 4)
                    .is_none_or(|mark| mark == b"PE\0\0")
            })
        }
        // A program for several processors, or one of Java.
        [0xca, 0xfe, 0xba, 0xbe, ..] => u32_be(sample, 4).is_some_and(|count| {
            (1..=16).contains(&count) || (45..=99).contains(&(count & 0xffff))
        }),
        // What Python makes of a program. Newer ones have more in front of the code.
        [_, 0x0c..=0x0f | 0xf2 | 0xf3, b'\r', b'\n', ..] => [8, 12, 16]
            .iter()
            .any(|at| matches!(sample.get(*at), Some(0x63 | 0xe3))),
        _ => sample.starts_with(b"\0asm\x01\0\0\0") || sample.starts_with(b"BC\xc0\xde"),
    }
}

/// Where the strings start in the translations that a program loads. Lists of
/// their places come before them.
fn translations(sample: &[u8]) -> Option<u64> {
    let read = match sample {
        [0xde, 0x12, 0x04, 0x95, ..] => u32_le,
        [0x95, 0x04, 0x12, 0xde, ..] => u32_be,
        _ => return None,
    };
    let at = |at| read(sample, at).map(|number| number as u64);
    let (count, first, second) = (at(8)?, at(12)?, at(16)?);
    let (hashes, third) = (at(20)?, at(24)?);
    // The lists come one after another, and no program has that many texts.
    let end = (second + count * 8).max(third + hashes * 4);
    let is_whole = first >= 28 && second >= first + count * 8 && end < 16 << 20;
    is_whole.then_some(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_formats_by_their_start() {
        let ico = [
            &b"\0\0\x01\0\x01\0\x10\x10\0\0\x01\0\x20\0\x68\x04\0\0\x16\0\0\0"[..],
            &[0; 40],
        ]
        .concat();
        for (sample, format) in [
            (&b"\x1f\x8b\x08\0"[..], Format::Gzip),
            (b"BZh91AY&SY", Format::Bzip2),
            (b"PK\x05\x06", Format::Zip),
            (b"ID3\x03\0\0\0\0\0\0TIT2", Format::Media("sound")),
            (b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR", Format::Media("picture")),
            (
                b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0",
                Format::Media("picture"),
            ),
            (
                b"\xff\xd8\xff\xe0\0\x04ab\xff\xdb",
                Format::Media("picture"),
            ),
            (&ico, Format::Media("picture")),
            (b"\0\0\0\x18ftypmp42\0\0", Format::Media("film")),
            (b"\0\x01\0\0\0\x0c\0\x80\0\x03\0\x40", Format::Media("font")),
            (b"\x7fELF\x02\x01\x01\0", Format::Media("program")),
            (
                b"\xa7\x0d\r\n\0\0\0\0abcdefgh\xe3\0",
                Format::Media("program"),
            ),
            (b"%PDF-1.7\n", Format::Closed("a PDF")),
            (b"ORC\n\x0b\n\x03\0\0\0", Format::Closed("an ORC file")),
            (b"PAR1\x15\x04\x15\x10", Format::Closed("a Parquet file")),
            (
                &[&b"070701"[..], &[b'0'; 104]].concat(),
                Format::Closed("a cpio archive"),
            ),
        ] {
            assert_eq!(Format::of(sample), format, "{}", sample.escape_ascii());
        }
    }

    #[test]
    fn a_text_can_start_like_any_format() {
        let row = ";mail;iban\n1;ada@made-up-mail.eu;NL73TEST0000000123\n".repeat(20);
        let marks = CLOSED
            .iter()
            .map(|(mark, _)| *mark)
            .filter(|mark| mark.iter().all(u8::is_ascii_graphic));
        let others: [&[u8]; 30] = [
            b"",
            b"Tariftyp",
            b"Schaftyp",
            b"1\r\r\n",
            b"\0\x01\0\0\0\xff\xff\xff\xff",
            b"ORCID",
            b"070701 12:00:00",
            b"070707",
            b"BZh9",
            b"MZ",
            b"GIF89a",
            b"GIF87a",
            b"ID3",
            b"RIFF1234WAVE",
            b"RIFFs and AVI ",
            b"OTTO",
            b"true",
            b"wOFF",
            b"ttcf",
            b"OggS",
            b"fLaC",
            b"8BPS",
            b"II*",
            b"%PDF",
            b"!<arch>",
            b"$ANSIBLE_VAULT;x",
            b"PK",
            b"\xef\xbb\xbf",
            b"\xff\xfe",
            b"BC",
        ];
        for mark in marks.chain(others) {
            let text = [mark, row.as_bytes()].concat();
            assert_eq!(
                Format::of(&text),
                Format::Text(0),
                "{}",
                mark.escape_ascii()
            );
        }
    }
}
