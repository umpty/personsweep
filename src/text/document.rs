//! The text of documents that are written in XML, such as those of Word. Every
//! change of the letters starts a new tag there, also in the middle of a number.

use std::io::{self, Read};

const BLOCK: usize = 32 << 10;
/// A longer tag or entity is not one.
const LONGEST_TAG: usize = 64 << 10;
const LONGEST_ENTITY: usize = 10;

/// Whether this file in an archive is the text of a document.
pub(crate) fn is_document(name: &[u8]) -> bool {
    let name = String::from_utf8_lossy(name);
    let Some(name) = name.strip_suffix(".xml") else {
        return false;
    };
    name == "content"
        || name.starts_with("word/")
        || name.starts_with("ppt/slides/")
        || name.starts_with("ppt/notesSlides/")
}

/// Whether this file in an archive has the cells of a table.
pub(crate) fn is_sheet(name: &[u8]) -> bool {
    name == b"xl/sharedStrings.xml" || name.starts_with(b"xl/worksheets/")
}

/// Gives a text without its tags, with one line for each paragraph.
pub(crate) struct Document<R> {
    inner: R,
    state: State,
    /// The tag or entity that is read.
    held: Vec<u8>,
    ready: Vec<u8>,
    given: usize,
    is_done: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Text,
    Tag,
    Entity,
}

impl<R: Read> Document<R> {
    pub(crate) fn new(inner: R) -> Self {
        Self {
            inner,
            state: State::Text,
            held: Vec::new(),
            ready: Vec::new(),
            given: 0,
            is_done: false,
        }
    }

    fn take(&mut self, byte: u8) {
        match (self.state, byte) {
            (State::Text, b'<') => self.hold(State::Tag),
            (State::Text, b'&') => self.hold(State::Entity),
            (State::Text, _) => self.ready.push(byte),
            (State::Tag, b'>') => {
                self.ready.extend(meaning(&self.held));
                self.state = State::Text;
            }
            (State::Entity, b';') => {
                if let Some(character) = entity(&self.held) {
                    self.ready
                        .extend(character.encode_utf8(&mut [0; 4]).bytes());
                } else {
                    self.release();
                    self.ready.push(byte);
                }
                self.state = State::Text;
            }
            (State::Entity, _) if self.held.len() >= LONGEST_ENTITY || !byte.is_ascii_graphic() => {
                self.release();
                self.state = State::Text;
                self.take(byte);
            }
            (State::Tag, _) if self.held.len() >= LONGEST_TAG => {
                self.release();
                self.ready.push(byte);
                self.state = State::Text;
            }
            _ => self.held.push(byte),
        }
    }

    fn hold(&mut self, state: State) {
        self.state = state;
        self.held.clear();
    }

    /// What was held is text after all.
    fn release(&mut self) {
        self.ready
            .push(if self.state == State::Tag { b'<' } else { b'&' });
        self.ready.append(&mut self.held);
    }
}

/// What a tag stands for in the text.
fn meaning(tag: &[u8]) -> Option<u8> {
    let is_end = tag.first() == Some(&b'/');
    let tag = &tag[usize::from(is_end)..];
    let length = tag
        .iter()
        .position(|byte| byte.is_ascii_whitespace() || *byte == b'/')
        .unwrap_or(tag.len());
    let name = &tag[..length];
    let name = name
        .iter()
        .position(|byte| *byte == b':')
        .map_or(name, |colon| &name[colon + 1..]);
    match (name, is_end) {
        (b"p" | b"h" | b"instrText", true) | (b"br" | b"cr" | b"line-break", false) => Some(b'\n'),
        (b"tab" | b"s", false) => Some(b' '),
        (b"noBreakHyphen", false) => Some(b'-'),
        _ => None,
    }
}

fn entity(name: &[u8]) -> Option<char> {
    let name = str::from_utf8(name).ok()?;
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(digits) => u32::from_str_radix(digits, 16),
                None => number.parse(),
            };
            char::from_u32(code.ok()?)
        }
    }
}

impl<R: Read> Read for Document<R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        while self.given == self.ready.len() && !self.is_done {
            self.ready.clear();
            self.given = 0;
            let mut block = vec![0; BLOCK];
            let count = self.inner.read(&mut block)?;
            for byte in &block[..count] {
                self.take(*byte);
            }
            if count == 0 {
                self.is_done = true;
                if self.state != State::Text {
                    self.release();
                }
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

    fn text(xml: &str) -> String {
        let mut text = String::new();
        Document::new(xml.as_bytes())
            .read_to_string(&mut text)
            .unwrap();
        text
    }

    #[test]
    fn a_number_in_several_pieces_is_whole() {
        let xml = "<w:p><w:r><w:t>IBAN NL73 </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>TEST</w:t></w:r></w:p><w:p>b</w:p>";
        assert_eq!(text(xml), "IBAN NL73 TEST\nb\n");
        assert_eq!(
            text("a<text:s/>b<text:line-break/>c&#45;d&amp;e&#x2d;f"),
            "a b\nc-d&e-f"
        );
    }

    #[test]
    fn what_is_not_a_tag_stays() {
        assert_eq!(text("1 & 2 &nope; 3 < 4"), "1 & 2 &nope; 3 < 4");
        let long = format!("<{}", "x".repeat(LONGEST_TAG + 5));
        assert_eq!(text(&long), long);
    }

    #[test]
    fn knows_the_files_of_documents() {
        assert!(
            is_document(b"word/document.xml")
                && is_document(b"content.xml")
                && is_document(b"ppt/slides/slide1.xml")
        );
        assert!(!is_document(b"xl/sharedStrings.xml") && !is_document(b"config.xml"));
        assert!(is_sheet(b"xl/sharedStrings.xml") && !is_sheet(b"xl/styles.xml"));
    }
}
