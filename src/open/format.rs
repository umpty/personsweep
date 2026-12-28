//! Tells from the first bytes what a file is.

use super::tar;
use crate::text::Encoding;

/// How many bytes of the start are needed.
pub(super) const SAMPLE: usize = 8 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    Text,
    /// All strings in it are plain text, such as the translations of a program.
    Strings,
    Wide(Encoding),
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
    Unknown,
}

const CLOSED: &[(&[u8], &str)] = &[
    (
        b"SQLite format 3\0",
        "a SQLite database. This reads it: sqlite3 FILE .dump | personsweep scan -",
    ),
    (
        b"PGDMP",
        "a PostgreSQL dump in its own format. This reads it: pg_restore -f - FILE | personsweep scan -",
    ),
    (b"%PDF-", "a PDF"),
    (
        b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1",
        "an old document of Office or a mail of Outlook",
    ),
    (b"7z\xbc\xaf\x27\x1c", "a 7z archive"),
    (b"Rar!\x1a\x07", "a RAR archive"),
    (b"MSCF\0\0\0\0", "a CAB archive"),
    (b"!<arch>\n", "an ar archive or a Debian package"),
    (b"\xed\xab\xee\xdb", "an RPM package"),
    (b"070701", "a cpio archive"),
    (b"070707", "a cpio archive"),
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
    (b"age-encryption.org/", "encrypted"),
    (b"-----BEGIN AGE ENCRYPTED FILE", "encrypted"),
    (b"-----BEGIN PGP MESSAGE", "encrypted"),
    (b"$ANSIBLE_VAULT;", "encrypted"),
    (b"\x8c\x0d\x04", "encrypted"),
    (b"\x85\x01\x0c\x03", "encrypted"),
    (b"\x85\x02\x0c\x03", "encrypted"),
    (b"\x84\x5e\x03", "encrypted"),
    (b"bplist00", "a property list of macOS"),
];

const MEDIA: &[(&[u8], &str)] = &[
    (b"\x89PNG\r\n\x1a\n", "picture"),
    (b"\xff\xd8\xff", "picture"),
    (b"GIF87a", "picture"),
    (b"GIF89a", "picture"),
    (b"II*\0", "picture"),
    (b"MM\0*", "picture"),
    (b"8BPS", "picture"),
    (b"\0\0\x01\0", "picture"),
    (b"ID3\x02", "sound"),
    (b"ID3\x03", "sound"),
    (b"ID3\x04", "sound"),
    (b"fLaC", "sound"),
    (b"OggS", "sound"),
    (b"\x1aE\xdf\xa3", "film"),
    (b"\0\0\x01\xba", "film"),
    (b"\xff\xfb", "sound"),
    (b"\xff\xf3", "sound"),
    (b"\xff\xf2", "sound"),
    (b"\0\0\0\x0cjP  ", "picture"),
    (b"\0\0\0\x01Bud1", "Finder file"),
    (b"\0\x05\x16\x07", "Finder file"),
    (b"wOFF", "font"),
    (b"wOF2", "font"),
    (b"\0\x01\0\0\0", "font"),
    (b"OTTO", "font"),
    (b"true\0", "font"),
    (b"ttcf", "font"),
    (b"\x7fELF", "program"),
    (b"MZ", "program"),
    (b"\xcf\xfa\xed\xfe", "program"),
    (b"\xce\xfa\xed\xfe", "program"),
    (b"\xca\xfe\xba\xbe", "program"),
    (b"\0asm", "program"),
    (b"BC\xc0\xde", "program"),
];

impl Format {
    pub(super) fn of(sample: &[u8]) -> Self {
        let find = |table: &'static [(&'static [u8], &'static str)],
                    is_sought: fn(&[u8]) -> bool| {
            let mut known = table.iter().filter(|(magic, _)| is_sought(magic));
            let found = known.find(|(magic, _)| sample.starts_with(magic));
            found.map(|(_, what)| *what)
        };
        // A mark of plain letters can be the start of a text as well.
        let is_clear = |magic: &[u8]| !magic.iter().all(u8::is_ascii_graphic);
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
            [b'R', b'I', b'F', b'F', _, _, _, _, kind @ ..] => match kind {
                [b'W', b'E', b'B', b'P', ..] => return Self::Media("picture"),
                [b'W', b'A', b'V', b'E', ..] => return Self::Media("sound"),
                [b'A', b'V', b'I', b' ', ..] => return Self::Media("film"),
                _ => {}
            },
            [_, _, _, _, b'f', b't', b'y', b'p', ..] => return Self::Media("film"),
            // What Python makes of a program.
            [_, b'\r', b'\r', b'\n', ..] => return Self::Media("program"),
            // The translations that programs load.
            [0xde, 0x12, 0x04, 0x95, ..] | [0x95, 0x04, 0x12, 0xde, ..] => return Self::Strings,
            _ => {}
        }
        if tar::is_header(sample) {
            return Self::Tar;
        }
        if let Some(what) = find(CLOSED, |_| true) {
            return Self::Closed(what);
        }
        if let Some(what) = find(MEDIA, is_clear) {
            return Self::Media(what);
        }
        if is_text(sample) {
            return Self::Text;
        }
        if let Some(what) = find(MEDIA, |_| true) {
            return Self::Media(what);
        }
        if let Some(encoding) = Encoding::of(sample) {
            return Self::Wide(encoding);
        }
        Self::Unknown
    }
}

/// Text can have zeros in it, as after a crash or between names, and letters in
/// an old encoding, but hardly any other bytes that are not text.
fn is_text(sample: &[u8]) -> bool {
    if sample.starts_with(b"\xff\xfe") || sample.starts_with(b"\xfe\xff") {
        return false;
    }
    let zeros = memchr::memchr_iter(0, sample).count();
    let strange = sample
        .iter()
        .filter(|byte| matches!(byte, 1..=8 | 14..=26 | 28..=31 | 127))
        .count();
    let foreign: usize = sample
        .utf8_chunks()
        .map(|chunk| chunk.invalid().len())
        .sum();
    let used = sample.len() - zeros;
    if used == 0 {
        return true;
    }
    // Every second byte is a zero in a text of two bytes for each character.
    let is_wide = zeros * 5 > sample.len() * 2 && Encoding::of(sample).is_some();
    let is_dense = zeros * 10 < sample.len()
        || sample[..zeros.min(sample.len())]
            .iter()
            .all(|byte| *byte == 0);
    // Without any strange byte many foreign ones are letters, such as Greek ones.
    let is_letters = foreign * 10 <= used * 3 || strange == 0 && zeros == 0 && used >= 64;
    !is_wide && is_dense && strange * 50 <= used && is_letters
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_formats_by_their_start() {
        for (sample, format) in [
            (&b"plain text\n"[..], Format::Text),
            (b"", Format::Text),
            (b"caf\xe9 in an old encoding\n", Format::Text),
            (b"\0\0\0\0\0\0a line after a crash\n", Format::Text),
            (b"\x1f\x8b\x08\0", Format::Gzip),
            (b"BZh91AY&SY", Format::Bzip2),
            (b"BZh9 is how a text can start", Format::Text),
            (b"MZ is a text too, just as GIF89", Format::Text),
            (b"PK\x05\x06", Format::Zip),
            (b"ID3 is how a text can start", Format::Text),
            (b"ID3\x03\0\0\0\0\0\0TIT2", Format::Media("sound")),
            (&[0xc3; 200], Format::Text),
            (b"\x89PNG\r\n\x1a\n\0\0\0\x0d", Format::Media("picture")),
            (b"%PDF-1.7\n", Format::Closed("a PDF")),
            (b"\x01\x02\x03\x04\x05\x06\x07", Format::Unknown),
            (b"\xff\xfeb\0s\0n\0", Format::Wide(Encoding::LittleEndian)),
        ] {
            assert_eq!(Format::of(sample), format, "{}", sample.escape_ascii());
        }
    }
}
