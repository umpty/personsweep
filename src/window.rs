//! A stream that can be looked at before it is read.

use std::io::{self, BufRead, Read};

use memchr::memchr;

const BLOCK: usize = 256 << 10;
/// Longer lines are read in pieces.
pub(crate) const LONGEST_LINE: usize = 1 << 20;
/// How far back a place is looked for where a long line can be cut.
const CUT: usize = 4 << 10;

/// Holds a part of a stream in memory.
pub(crate) struct Window<R> {
    inner: R,
    buffer: Vec<u8>,
    start: usize,
    end: usize,
    is_done: bool,
    /// What went wrong, told when all that came before it is taken.
    failure: Option<io::Error>,
    /// How many bytes are behind the start.
    passed: u64,
}

/// A line, or a piece of a long one.
pub(crate) struct Piece {
    start: usize,
    end: usize,
    next: usize,
    /// Whether the line ends here.
    pub is_last: bool,
}

impl<R: Read> Window<R> {
    pub(crate) fn new(inner: R) -> Self {
        Self {
            inner,
            buffer: Vec::new(),
            start: 0,
            end: 0,
            is_done: false,
            failure: None,
            passed: 0,
        }
    }

    pub(crate) fn into_inner(self) -> R {
        self.inner
    }

    pub(crate) fn passed(&self) -> u64 {
        self.passed
    }

    /// What is in memory of what comes next.
    pub(crate) fn ready(&self) -> &[u8] {
        &self.buffer[self.start..self.end]
    }

    /// Looks at up to `count` bytes. There are fewer only at the end.
    pub(crate) fn peek(&mut self, count: usize) -> io::Result<&[u8]> {
        while self.end - self.start < count && self.fill()? {}
        Ok(&self.buffer[self.start..self.end.min(self.start + count)])
    }

    /// Reads more behind what is there, and returns whether there was any.
    pub(crate) fn fill(&mut self) -> io::Result<bool> {
        if self.start == self.end
            && let Some(error) = self.failure.take()
        {
            return Err(error);
        }
        if self.is_done || self.failure.is_some() {
            return Ok(false);
        }
        if self.start > 0 && (self.start == self.end || self.end + BLOCK > self.buffer.len()) {
            self.buffer.copy_within(self.start..self.end, 0);
            self.end -= self.start;
            self.start = 0;
        }
        if self.end + BLOCK > self.buffer.len() {
            self.buffer.resize(self.end + BLOCK, 0);
        }
        loop {
            match self.inner.read(&mut self.buffer[self.end..]) {
                Ok(0) => {
                    self.is_done = true;
                    return Ok(false);
                }
                Ok(count) => {
                    self.end += count;
                    return Ok(true);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if self.start == self.end => return Err(error),
                Err(error) => {
                    self.failure = Some(error);
                    return Ok(false);
                }
            }
        }
    }

    pub(crate) fn skip(&mut self, count: usize) {
        debug_assert!(
            count <= self.end - self.start,
            "only what is there is skipped"
        );
        self.start += count;
        self.passed += count as u64;
    }

    /// The next byte, which stays.
    pub(crate) fn next(&mut self) -> io::Result<Option<u8>> {
        if self.start == self.end && !self.fill()? {
            return Ok(None);
        }
        Ok(Some(self.buffer[self.start]))
    }

    /// Finds the next line without its end, or a piece of one that is too long.
    pub(crate) fn piece(&mut self) -> io::Result<Option<Piece>> {
        let mut searched = 0;
        loop {
            let ready = &self.buffer[self.start..self.end];
            if let Some(length) = memchr(b'\n', &ready[searched..]) {
                let length = searched + length;
                let is_return = length > 0 && ready[length - 1] == b'\r';
                return Ok(Some(Piece {
                    start: self.start,
                    end: self.start + length - usize::from(is_return),
                    next: self.start + length + 1,
                    is_last: true,
                }));
            }
            searched = ready.len();
            if searched >= LONGEST_LINE {
                let length = cut(ready);
                return Ok(Some(Piece {
                    start: self.start,
                    end: self.start + length,
                    next: self.start + length,
                    is_last: false,
                }));
            }
            if !self.fill()? {
                return Ok((searched > 0).then_some(Piece {
                    start: self.start,
                    end: self.end,
                    next: self.end,
                    is_last: true,
                }));
            }
        }
    }

    pub(crate) fn text(&self, piece: &Piece) -> &[u8] {
        &self.buffer[piece.start..piece.end]
    }

    pub(crate) fn finish(&mut self, piece: &Piece) {
        self.skip(piece.next - piece.start);
    }
}

impl<R: Read> Read for Window<R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.start == self.end && !self.fill()? {
            return Ok(0);
        }
        let count = into.len().min(self.end - self.start);
        into[..count].copy_from_slice(&self.buffer[self.start..self.start + count]);
        self.skip(count);
        Ok(count)
    }
}

impl<R: Read> BufRead for Window<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.start == self.end {
            self.fill()?;
        }
        Ok(self.ready())
    }

    fn consume(&mut self, count: usize) {
        self.skip(count);
    }
}

/// Where a long text is cut, so that no value is cut in two or from its label.
pub(crate) fn cut(text: &[u8]) -> usize {
    let from = text.len().saturating_sub(CUT);
    let near = &text[from..];
    let field = near
        .iter()
        .rposition(|byte| b",;}|&\t\0".contains(byte))
        .map(|at| at + 1);
    let tag = || {
        near.windows(2)
            .rposition(|pair| pair[0] == b'<' && pair[1] != b'/')
    };
    let word = || near.iter().rposition(|byte| *byte == b' ').map(|at| at + 1);
    let near_end = field.or_else(tag).or_else(word);
    near_end
        .filter(|at| from + at > 0)
        .map_or(text.len(), |at| from + at)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gives a few bytes at a time.
    struct Slow<'text>(&'text [u8]);

    impl Read for Slow<'_> {
        fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
            let count = self.0.len().min(into.len()).min(3);
            into[..count].copy_from_slice(&self.0[..count]);
            self.0 = &self.0[count..];
            Ok(count)
        }
    }

    fn lines(text: &[u8]) -> Vec<(String, bool)> {
        let mut window = Window::new(Slow(text));
        let mut lines = Vec::new();
        while let Some(piece) = window.piece().unwrap() {
            let text = String::from_utf8_lossy(window.text(&piece)).into_owned();
            lines.push((text, piece.is_last));
            window.finish(&piece);
        }
        assert_eq!(window.passed(), text.len() as u64);
        lines
    }

    #[test]
    fn reads_lines_with_and_without_an_end() {
        let of = |text: &[u8]| {
            lines(text)
                .into_iter()
                .map(|line| line.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(of(b"one\r\ntwo\n\nlast"), ["one", "two", "", "last"]);
        assert_eq!(of(b"one\n"), ["one"]);
        assert_eq!(of(b""), [] as [String; 0]);
    }

    #[test]
    fn cuts_a_long_line_between_two_fields() {
        let field = "123456789,";
        let text = field.repeat(LONGEST_LINE / 5);
        let mut window = Window::new(text.as_bytes());
        let mut all = Vec::new();
        let mut pieces = 0;
        while let Some(piece) = window.piece().unwrap() {
            assert!(window.text(&piece).ends_with(b","));
            all.extend_from_slice(window.text(&piece));
            window.finish(&piece);
            pieces += 1;
        }
        assert_eq!(all, text.as_bytes());
        assert!(pieces >= 2, "{pieces}");
    }

    #[test]
    fn a_failure_loses_nothing_that_came_before() {
        struct Broken(bool);
        impl Read for Broken {
            fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
                if std::mem::replace(&mut self.0, true) {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                into[..8].copy_from_slice(b"one\ntwo ");
                Ok(8)
            }
        }
        let mut window = Window::new(Broken(false));
        assert_eq!(window.peek(100).unwrap(), b"one\ntwo ");
        for expected in [&b"one"[..], b"two "] {
            let piece = window.piece().unwrap().unwrap();
            assert_eq!(window.text(&piece), expected);
            window.finish(&piece);
        }
        assert!(window.piece().is_err());
    }

    #[test]
    fn looks_without_taking() {
        let mut window = Window::new(Slow(b"abcdef"));
        assert_eq!(window.peek(5).unwrap(), b"abcde");
        assert_eq!(window.peek(50).unwrap(), b"abcdef");
        let mut all = String::new();
        window.read_to_string(&mut all).unwrap();
        assert_eq!(all, "abcdef");
    }
}
