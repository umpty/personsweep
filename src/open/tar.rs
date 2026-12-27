//! Walks through a tar archive.

use std::io::{self, Read};

use crate::window::Window;

const BLOCK: usize = 512;
/// The longest list of extra fields, or name, of one file.
const LONGEST_FIELDS: u64 = 1 << 20;

pub(super) struct Entry {
    pub(super) name: Vec<u8>,
    /// Whether there is content to read, and not only a name.
    pub(super) is_file: bool,
    size: u64,
}

fn damaged(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// Whether a block is the header of a file: its sum has to be right.
pub(super) fn is_header(block: &[u8]) -> bool {
    let Some(block) = block.get(..BLOCK) else {
        return false;
    };
    let Some(expected) = number(&block[148..156]) else {
        return false;
    };
    let sum: u64 = block
        .iter()
        .enumerate()
        .map(|(at, byte)| {
            u64::from(if (148..156).contains(&at) {
                b' '
            } else {
                *byte
            })
        })
        .sum();
    block[0] != 0 && sum == expected
}

/// A number in octal digits, or in the bytes of GNU for a large one.
fn number(field: &[u8]) -> Option<u64> {
    if field[0] & 0x80 != 0 {
        return field[1..]
            .iter()
            .try_fold(u64::from(field[0] & 0x7f), |sum, byte| {
                sum.checked_mul(256).map(|sum| sum | u64::from(*byte))
            });
    }
    let digits = field.trim_ascii();
    let end = digits
        .iter()
        .position(|byte| *byte == 0 || *byte == b' ')
        .unwrap_or(digits.len());
    digits[..end]
        .iter()
        .try_fold(0_u64, |sum, byte| match byte {
            b'0'..=b'7' => sum.checked_mul(8).map(|sum| sum + u64::from(byte - b'0')),
            _ => None,
        })
}

fn text(field: &[u8]) -> &[u8] {
    let end = field
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(field.len());
    &field[..end]
}

/// What the entry before a file says about it.
#[derive(Default)]
struct Extra {
    name: Option<Vec<u8>>,
    size: Option<u64>,
    /// Whether the content starts with a list of where the holes are.
    has_map: bool,
}

impl Extra {
    /// Reads the fields `length key=value` of a pax header.
    fn read(&mut self, mut fields: &[u8]) {
        while let Some(space) = fields.iter().position(|byte| *byte == b' ') {
            let length = str::from_utf8(&fields[..space])
                .ok()
                .and_then(|length| length.parse::<usize>().ok());
            let Some(field) = length.and_then(|length| fields.get(space + 1..length)) else {
                return;
            };
            fields = &fields[length.unwrap_or(fields.len())..];
            let field = field.strip_suffix(b"\n").unwrap_or(field);
            if let Some(name) = field
                .strip_prefix(b"path=")
                .or_else(|| field.strip_prefix(b"GNU.sparse.name="))
            {
                self.name = Some(name.to_vec());
            } else if field == b"GNU.sparse.major=1" {
                self.has_map = true;
            } else if let Some(size) = field.strip_prefix(b"size=") {
                self.size = str::from_utf8(size).ok().and_then(|size| size.parse().ok());
            }
        }
    }
}

/// Goes to the next file, or returns nothing at the end.
pub(super) fn next<R: Read>(window: &mut Window<R>) -> io::Result<Option<Entry>> {
    let mut extra = Extra::default();
    loop {
        let block = window.peek(BLOCK)?;
        if block.iter().all(|byte| *byte == 0) {
            // Zeros end an archive, and another one can follow.
            let length = block.len();
            if length == 0 {
                return Ok(None);
            }
            window.skip(length);
            continue;
        }
        if !is_header(block) {
            return Err(damaged("not a header"));
        }
        let mut block = block.to_vec();
        window.skip(BLOCK);
        let kind = block[156];
        let size = number(&block[124..136]).ok_or_else(|| damaged("no size"))?;
        match kind {
            b'x' | b'L' if size <= LONGEST_FIELDS => {
                let mut fields = Vec::new();
                let entry = Entry {
                    name: Vec::new(),
                    is_file: true,
                    size,
                };
                content(window, &entry).read_to_end(&mut fields)?;
                finish(window, &entry, fields.len() as u64)?;
                if kind == b'x' {
                    extra.read(&fields);
                } else {
                    extra.name = Some(text(&fields).to_vec());
                }
                continue;
            }
            b'x' | b'L' => return Err(damaged("a name that is too long")),
            _ => {}
        }
        // The map of a file with holes can go on behind the header.
        while kind == b'S' && block[if block[156] == b'S' { 482 } else { 504 }] != 0 {
            let more = window.peek(BLOCK)?;
            if more.len() < BLOCK {
                return Err(damaged("no end"));
            }
            block = more.to_vec();
            block[156] = 0;
            window.skip(BLOCK);
        }
        let has_map = extra.has_map;
        let mut entry = named(&block, kind, size, extra);
        if has_map {
            entry.size = entry
                .size
                .checked_sub(skip_map(window)?)
                .ok_or_else(|| damaged("no end"))?;
        }
        return Ok(Some(entry));
    }
}

/// Skips the list of the parts of a file with holes: how many there are, and two
/// numbers for each, one on a line. It fills whole blocks.
fn skip_map<R: Read>(window: &mut Window<R>) -> io::Result<u64> {
    let (mut lines, mut expected, mut skipped, mut count) = (0_u64, None, 0, 0_u64);
    loop {
        let block = window.peek(BLOCK)?;
        if block.len() < BLOCK {
            return Err(damaged("no end"));
        }
        for byte in block {
            match byte {
                b'0'..=b'9' if expected.is_none() => {
                    count = count
                        .saturating_mul(10)
                        .saturating_add(u64::from(byte - b'0'));
                }
                b'\n' => {
                    lines += 1;
                    expected.get_or_insert_with(|| count.saturating_mul(2).saturating_add(1));
                }
                _ => {}
            }
            if expected == Some(lines) {
                break;
            }
        }
        window.skip(BLOCK);
        skipped += BLOCK as u64;
        if expected.is_some_and(|expected| lines >= expected) {
            return Ok(skipped);
        }
    }
}

fn named(header: &[u8], kind: u8, size: u64, extra: Extra) -> Entry {
    let short = text(&header[..100]);
    let prefix = text(&header[345..500]);
    let name = extra.name.unwrap_or_else(|| {
        if header[257..263] == *b"ustar\0" && !prefix.is_empty() {
            [prefix, b"/", short].concat()
        } else {
            short.to_vec()
        }
    });
    // Links, devices and directories have no content, whatever their size says.
    let has_content = !matches!(kind, b'1'..=b'6');
    Entry {
        name,
        is_file: has_content && !matches!(kind, b'g' | b'K' | b'V'),
        size: if has_content {
            extra.size.unwrap_or(size)
        } else {
            0
        },
    }
}

pub(super) fn content<'window, R: Read>(
    window: &'window mut Window<R>,
    entry: &Entry,
) -> io::Take<&'window mut Window<R>> {
    window.take(entry.size)
}

/// Goes behind the content, of which `read` bytes were read.
pub(super) fn finish<R: Read>(window: &mut Window<R>, entry: &Entry, read: u64) -> io::Result<()> {
    let padding = (BLOCK as u64 - entry.size % BLOCK as u64) % BLOCK as u64;
    let rest = entry.size - read;
    let skipped = io::copy(&mut window.take(rest), &mut io::sink())?;
    if skipped < rest {
        return Err(damaged("no end"));
    }
    // The last block does not have to be filled up.
    io::copy(&mut window.take(padding), &mut io::sink())?;
    Ok(())
}
