//! Texts in which every character takes two bytes, as Windows writes them.

use std::io::{self, Read};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Encoding {
    LittleEndian,
    BigEndian,
}

impl Encoding {
    /// Tells from the mark at the start, or from the zeros in it.
    pub(crate) fn of(sample: &[u8]) -> Option<Self> {
        match sample {
            [0xff, 0xfe, 0, 0, ..] => None,
            [0xff, 0xfe, ..] => Some(Self::LittleEndian),
            [0xfe, 0xff, ..] => Some(Self::BigEndian),
            _ => Self::by_zeros(sample),
        }
    }

    fn by_zeros(sample: &[u8]) -> Option<Self> {
        let pairs = sample.len() / 2;
        if pairs < 4 {
            return None;
        }
        let half = |odd: usize| sample[..pairs * 2].iter().skip(odd).step_by(2);
        let zeros = |odd: usize| half(odd).filter(|byte| **byte == 0).count();
        let is_text = |odd: usize| {
            half(odd)
                .filter(|byte| matches!(byte, 0..=8 | 14..=31))
                .count()
                * 50
                < pairs
        };
        if zeros(1) * 10 > pairs * 7 && is_text(0) {
            Some(Self::LittleEndian)
        } else if zeros(0) * 10 > pairs * 7 && is_text(1) {
            Some(Self::BigEndian)
        } else {
            None
        }
    }
}

/// Gives a text in UTF-8 that is written in two bytes for each character.
pub(crate) struct Utf8<R> {
    inner: R,
    encoding: Encoding,
    rest: Vec<u8>,
    high: Option<u16>,
    ready: Vec<u8>,
    given: usize,
}

impl<R: Read> Utf8<R> {
    pub(crate) fn new(inner: R, encoding: Encoding) -> Self {
        Self {
            inner,
            encoding,
            rest: Vec::new(),
            high: None,
            ready: Vec::new(),
            given: 0,
        }
    }

    fn refill(&mut self) -> io::Result<bool> {
        let mut block = vec![0; 32 << 10];
        let count = self.inner.read(&mut block)?;
        self.rest.extend_from_slice(&block[..count]);
        if count == 0 {
            return Ok(false);
        }
        self.ready.clear();
        self.given = 0;
        let whole = self.rest.len() / 2 * 2;
        for pair in self.rest[..whole].as_chunks::<2>().0 {
            let unit = match self.encoding {
                Encoding::LittleEndian => u16::from_le_bytes([pair[0], pair[1]]),
                Encoding::BigEndian => u16::from_be_bytes([pair[0], pair[1]]),
            };
            let units = match (self.high.take(), unit) {
                (None, 0xd800..=0xdbff) => {
                    self.high = Some(unit);
                    continue;
                }
                (None, _) => [Some(unit), None],
                (Some(high), _) => [Some(high), Some(unit)],
            };
            for character in char::decode_utf16(units.into_iter().flatten()) {
                let character = character.unwrap_or(char::REPLACEMENT_CHARACTER);
                self.ready
                    .extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
            }
        }
        self.rest.drain(..whole);
        Ok(true)
    }
}

impl<R: Read> Read for Utf8<R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        while self.given == self.ready.len() {
            if !self.refill()? {
                return Ok(0);
            }
        }
        let count = into.len().min(self.ready.len() - self.given);
        into[..count].copy_from_slice(&self.ready[self.given..self.given + count]);
        self.given += count;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_orders_with_and_without_a_mark() {
        let text =
            "bsn;n\u{e4}me\r\n999\u{1f600};x\r\n1;2;3;4;5;6;7;8;9;10;11;12;13;14;15;16;17\r\n";
        for mark in ["", "\u{feff}"] {
            let units: Vec<u16> = format!("{mark}{text}").encode_utf16().collect();
            let little: Vec<u8> = units.iter().flat_map(|unit| unit.to_le_bytes()).collect();
            let big: Vec<u8> = units.iter().flat_map(|unit| unit.to_be_bytes()).collect();
            for (bytes, encoding) in [(little, Encoding::LittleEndian), (big, Encoding::BigEndian)]
            {
                assert_eq!(Encoding::of(&bytes), Some(encoding));
                let mut read = String::new();
                Utf8::new(&bytes[..], encoding)
                    .read_to_string(&mut read)
                    .unwrap();
                assert_eq!(read, format!("{mark}{text}"));
            }
        }
    }

    #[test]
    fn other_content_is_left_alone() {
        assert_eq!(Encoding::of(b"plain text, one byte each"), None);
        assert_eq!(Encoding::of(&[0; 64]), None);
        assert_eq!(Encoding::of(b""), None);
    }
}
