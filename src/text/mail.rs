//! Text that is encoded inside other text: the parts of a mail, an address with its
//! content in it, and the values of an LDIF file. Quoted-printable is decoded.
//! The rest is not, and the file is named as not wholly read.

/// The header of the part of a mail that is read now, and how its body is written.
#[derive(Default)]
pub(super) struct Mime {
    kind: Vec<u8>,
    is_base64: bool,
    is_quoted: bool,
    /// Whether the body that is read now is quoted-printable.
    pub(super) in_quoted: bool,
}

/// What a line of a mail means for what follows.
pub(super) enum Effect {
    Nothing,
    /// The body that starts here is encoded in a way that is not read.
    Encoded,
}

fn lowered(bytes: &[u8]) -> Vec<u8> {
    bytes.trim_ascii().to_ascii_lowercase()
}

fn value<'line>(line: &'line [u8], name: &[u8]) -> Option<&'line [u8]> {
    let start = line.get(..name.len())?;
    start
        .eq_ignore_ascii_case(name)
        .then(|| &line[name.len()..])
}

/// Content of this type is counted as what it is, and not looked into.
fn is_media(kind: &[u8]) -> bool {
    [
        &b"image/"[..],
        b"audio/",
        b"video/",
        b"font/",
        b"application/font",
        b"application/x-font",
        b"application/pdf",
    ]
    .iter()
    .any(|start| kind.starts_with(start))
}

impl Mime {
    pub(super) fn line(&mut self, line: &[u8]) -> Effect {
        let line = line.trim_ascii_end();
        if line.is_empty() {
            let encoded = self.is_base64 && !is_media(&self.kind);
            self.in_quoted = self.is_quoted;
            self.kind.clear();
            (self.is_base64, self.is_quoted) = (false, false);
            return if encoded {
                Effect::Encoded
            } else {
                Effect::Nothing
            };
        }
        if line.starts_with(b"--") {
            *self = Self::default();
        } else if let Some(kind) = value(line, b"content-type:") {
            self.kind = lowered(kind);
        } else if let Some(how) = value(line, b"content-transfer-encoding:") {
            let how = lowered(how);
            self.is_base64 = how == b"base64";
            self.is_quoted = how == b"quoted-printable";
        }
        Effect::Nothing
    }
}

/// Whether a line is the start of what is written as quoted-printable, or any other
/// that the line says.
pub(super) fn is_header(line: &[u8]) -> bool {
    line.first()
        .is_none_or(|byte| matches!(byte, b'C' | b'c' | b'-' | b'\r' | b'\n' | b' ' | b'\t'))
}

/// The line with its `=` signs decoded, and whether the line goes on in the next.
pub(super) fn quoted(line: &[u8]) -> (Vec<u8>, bool) {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let (line, goes_on) = match line.strip_suffix(b"=") {
        Some(line) => (line, true),
        None => (line, false),
    };
    let mut decoded = Vec::with_capacity(line.len());
    let mut at = 0;
    while at < line.len() {
        let hex = |byte: u8| char::from(byte).to_digit(16);
        match line[at..] {
            [b'=', high, low, ..] if hex(high).is_some() && hex(low).is_some() => {
                let value = hex(high).unwrap_or(0) * 16 + hex(low).unwrap_or(0);
                decoded.push(u8::try_from(value).unwrap_or(b'?'));
                at += 3;
            }
            [byte, ..] => {
                decoded.push(byte);
                at += 1;
            }
            [] => break,
        }
    }
    (decoded, goes_on)
}

fn is_base64(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=' | b'-' | b'_')
}

/// Whether the line has content in base64 in it that is not a picture: in the
/// address of a link, or as the value of an attribute of LDIF.
pub(super) fn has_encoded(line: &[u8]) -> bool {
    if let Some(at) = memchr::memmem::find(line, b";base64,") {
        let kind = &line[..at];
        let start = memchr::memmem::rfind(kind, b"data:").map_or(0, |data| data + 5);
        let kind = lowered(&kind[start..]);
        let content = &line[at + 8..];
        if !is_media(&kind) && content.iter().take_while(|byte| is_base64(**byte)).count() >= 16 {
            return true;
        }
    }
    // `attribute:: value`
    let name = line
        .iter()
        .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b';'))
        .count();
    name > 0
        && line[name..].starts_with(b":: ")
        && line[name + 3..].trim_ascii().len() >= 4
        && line[name + 3..]
            .trim_ascii()
            .iter()
            .all(|byte| is_base64(*byte))
}
