//! Reads the list of files at the end of a zip archive, and the files.

use std::io::{self, Read, Seek, SeekFrom};

const END: usize = 22;
const LONGEST_COMMENT: usize = 0xffff;
/// The longest list of files that is held in memory.
const LONGEST_LIST: u64 = 512 << 20;

pub(super) struct Entry {
    pub(super) name: Vec<u8>,
    pub(super) is_encrypted: bool,
    pub(super) method: u16,
    pub(super) sum: u32,
    pub(super) size: u64,
    packed: u64,
    offset: u64,
}

fn damaged(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from(u32_at(bytes, at)) | u64::from(u32_at(bytes, at + 4)) << 32
}

fn bytes_at<R: Read + Seek>(archive: &mut R, at: u64, count: u64) -> io::Result<Vec<u8>> {
    archive.seek(SeekFrom::Start(at))?;
    let mut bytes = Vec::new();
    archive.take(count).read_to_end(&mut bytes)?;
    if (bytes.len() as u64) < count {
        return Err(damaged("no end"));
    }
    Ok(bytes)
}

/// Where the list of files is.
struct End {
    count: u64,
    size: u64,
    start: u64,
    /// What stands in front of the archive, as in one that unpacks itself.
    shift: u64,
}

/// Finds the record at the very end of the file. A comment can follow it, and
/// then its length has to fit exactly.
fn end<R: Read + Seek>(archive: &mut R, length: u64) -> io::Result<End> {
    let tail = length.min((END + LONGEST_COMMENT) as u64);
    let bytes = bytes_at(archive, length - tail, tail)?;
    let at = (0..=bytes.len().saturating_sub(END))
        .rev()
        .find(|at| {
            let record = &bytes[*at..];
            record.starts_with(b"PK\x05\x06")
                && record.len() >= END
                && usize::from(u16_at(record, 20)) == record.len() - END
        })
        .ok_or_else(|| damaged("no list of files"))?;
    let record = &bytes[at..];
    let position = length - tail + at as u64;
    if u16_at(record, 4) != 0 && u16_at(record, 4) != 0xffff {
        return Err(damaged("one part of several"));
    }
    let mut end = End {
        count: u64::from(u16_at(record, 10)),
        size: u64::from(u32_at(record, 12)),
        start: u64::from(u32_at(record, 16)),
        shift: 0,
    };
    let mut behind = position;
    if let Some((start, large)) = large_end(archive, position)? {
        (end.count, end.size, end.start) =
            (u64_at(&large, 32), u64_at(&large, 40), u64_at(&large, 48));
        behind = start;
    }
    let first = end
        .start
        .checked_add(end.size)
        .and_then(|list| behind.checked_sub(list));
    end.shift = first.ok_or_else(|| damaged("a list of files in the wrong place"))?;
    Ok(end)
}

/// The second record of a large archive and where it is. A pointer to it stands
/// right in front of the record at the end. The place in it is too low when
/// something stands in front of the archive.
fn large_end<R: Read + Seek>(archive: &mut R, position: u64) -> io::Result<Option<(u64, Vec<u8>)>> {
    const POINTER: u64 = 20;
    const RECORD: u64 = 56;
    let Some(pointer) = position.checked_sub(POINTER) else {
        return Ok(None);
    };
    let found = bytes_at(archive, pointer, POINTER)?;
    if !found.starts_with(b"PK\x06\x07") {
        return Ok(None);
    }
    for start in [Some(u64_at(&found, 8)), pointer.checked_sub(RECORD)]
        .into_iter()
        .flatten()
    {
        if start.checked_add(RECORD).is_some_and(|end| end <= pointer) {
            let record = bytes_at(archive, start, RECORD)?;
            if record.starts_with(b"PK\x06\x06") {
                return Ok(Some((start, record)));
            }
        }
    }
    Err(damaged("no list of files"))
}

/// The files in the archive, all that the list names.
pub(super) fn entries<R: Read + Seek>(archive: &mut R) -> io::Result<Vec<Entry>> {
    let length = archive.seek(SeekFrom::End(0))?;
    let end = end(archive, length)?;
    if end.size > LONGEST_LIST {
        return Err(damaged("a list of files that is too long"));
    }
    let list = bytes_at(archive, end.start + end.shift, end.size)?;
    let mut entries = Vec::new();
    let mut rest = &list[..];
    while rest.starts_with(b"PK\x01\x02") && rest.len() >= 46 {
        let (name, extra, comment) = (u16_at(rest, 28), u16_at(rest, 30), u16_at(rest, 32));
        let (name, extra) = (usize::from(name), usize::from(extra));
        let all = 46 + name + extra + usize::from(comment);
        if rest.len() < all {
            return Err(damaged("a list of files without an end"));
        }
        let mut entry = Entry {
            name: rest[46..46 + name].to_vec(),
            is_encrypted: u16_at(rest, 8) & 1 != 0,
            method: u16_at(rest, 10),
            sum: u32_at(rest, 16),
            packed: u64::from(u32_at(rest, 20)),
            size: u64::from(u32_at(rest, 24)),
            offset: u64::from(u32_at(rest, 42)),
        };
        entry.enlarge(&rest[46 + name..46 + name + extra]);
        entry.offset = entry
            .offset
            .checked_add(end.shift)
            .ok_or_else(|| damaged("a file in the wrong place"))?;
        entries.push(entry);
        rest = &rest[all..];
    }
    // The count can have lost its high part in an old program.
    if entries.len() as u64 & 0xffff != end.count & 0xffff {
        return Err(damaged("a list with other files than it says"));
    }
    Ok(entries)
}

impl Entry {
    pub(super) fn is_directory(&self) -> bool {
        self.name.ends_with(b"/") && self.size == 0
    }

    /// Takes the sizes that did not fit from the extra fields.
    fn enlarge(&mut self, mut extra: &[u8]) {
        while extra.len() >= 4 {
            let length = usize::from(u16_at(extra, 2));
            let Some(field) = extra.get(4..4 + length) else {
                return;
            };
            if u16_at(extra, 0) == 1 {
                let mut values = field
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|bytes| u64_at(bytes, 0));
                for value in [&mut self.size, &mut self.packed, &mut self.offset] {
                    if *value == 0xffff_ffff {
                        *value = values.next().unwrap_or(*value);
                    }
                }
            }
            extra = &extra[4 + length..];
        }
    }

    /// The bytes of the file as they are stored.
    pub(super) fn open<'archive, R: Read + Seek>(
        &self,
        archive: &'archive mut R,
    ) -> io::Result<io::Take<&'archive mut R>> {
        let header = bytes_at(archive, self.offset, 30)?;
        if !header.starts_with(b"PK\x03\x04") {
            return Err(damaged("no file where the list says"));
        }
        let skip = u64::from(u16_at(&header, 26)) + u64::from(u16_at(&header, 28));
        archive.seek(SeekFrom::Start(self.offset + 30 + skip))?;
        Ok(archive.take(self.packed))
    }
}

/// Fails at the end when the content is not what the list says.
pub(super) struct Checked<R> {
    inner: R,
    sum: crc32fast::Hasher,
    expected: u32,
    left: u64,
}

impl<R: Read> Checked<R> {
    pub(super) fn new(inner: R, entry: &Entry) -> Self {
        Self {
            inner,
            sum: crc32fast::Hasher::new(),
            expected: entry.sum,
            left: entry.size,
        }
    }
}

impl<R: Read> Read for Checked<R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(into)?;
        self.sum.update(&into[..count]);
        self.left = self
            .left
            .checked_sub(count as u64)
            .ok_or_else(|| damaged("more than the list says"))?;
        if count == 0
            && !into.is_empty()
            && (self.left > 0 || self.sum.clone().finalize() != self.expected)
        {
            return Err(damaged("a wrong sum"));
        }
        Ok(count)
    }
}
