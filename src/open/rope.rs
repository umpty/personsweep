//! Holds a whole archive in memory, in parts, so that nothing is copied when it
//! grows.

use std::io::{self, Read, Seek, SeekFrom};

use crate::memory::{Lease, Share};

/// So large that each part comes from the system itself and goes back to it at
/// once. Memory for smaller ones stays with the thread that had them. Only what is
/// written to is really taken.
const PART: usize = 33 << 20;
/// How much is asked for at once.
const STEP: usize = 1 << 20;

pub(super) struct Rope {
    parts: Vec<Vec<u8>>,
    length: u64,
    at: u64,
    lease: Lease,
}

impl Rope {
    /// Reads up to the end, or fails when it is more than there is memory for.
    pub(super) fn read(inner: &mut impl Read, share: &Share) -> io::Result<Self> {
        let mut rope = Self {
            parts: Vec::new(),
            length: 0,
            at: 0,
            lease: share.nothing(),
        };
        loop {
            if rope.length.is_multiple_of(PART as u64) {
                rope.parts.push(Vec::with_capacity(PART));
            }
            rope.lease.grow(STEP as u64)?;
            let part = rope.parts.last_mut().expect("there is one");
            let count = inner.by_ref().take(STEP as u64).read_to_end(part)?;
            rope.length += count as u64;
            if count < STEP {
                return Ok(rope);
            }
        }
    }
}

impl Read for Rope {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let at = usize::try_from(self.at).unwrap_or(usize::MAX);
        let Some(part) = self.parts.get(at / PART) else {
            return Ok(0);
        };
        let rest = part.get(at % PART..).unwrap_or_default();
        let count = rest.len().min(into.len());
        into[..count].copy_from_slice(&rest[..count]);
        self.at += count as u64;
        Ok(count)
    }
}

impl Seek for Rope {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let place = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.length.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = place.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_back_what_it_read_from_any_place() {
        let bytes: Vec<u8> = (0..(66 << 20) + 7_u32)
            .map(|at| at.to_le_bytes()[1])
            .collect();
        let mut rope = Rope::read(&mut &bytes[..], &Share::default()).unwrap();
        for start in [0, 5, PART - 1, PART, 2 * PART + 6, 2 * PART + 7] {
            rope.seek(SeekFrom::Start(start as u64)).unwrap();
            let mut rest = Vec::new();
            rope.read_to_end(&mut rest).unwrap();
            assert_eq!(rest, bytes[start..], "{start}");
        }
        assert_eq!(rope.seek(SeekFrom::End(-7)).unwrap(), 2 * PART as u64);
        assert!(rope.seek(SeekFrom::End(-1 << 40)).is_err());
    }
}
