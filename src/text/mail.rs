//! Mail as a format: headers, headers that go on in the next line, parts, their
//! boundaries, parts inside parts, and the next mail of a mailbox. Every line is
//! searched as it stands. What is written as quoted-printable is searched once more
//! as it reads, and what is in base64 is counted or named.

/// How the body of a part is written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Body {
    Plain,
    Quoted,
}

/// What a header says, once it is whole.
#[derive(Default)]
struct Head {
    kind: Vec<u8>,
    boundary: Option<Vec<u8>>,
    is_base64: bool,
    is_quoted: bool,
}

/// What a line of a mail means for the lines that follow.
pub(super) enum Effect {
    Nothing,
    /// The body that starts here is in base64 and is not read.
    Encoded,
    /// The body that starts here is a picture, sound, film or font in base64.
    Media(&'static str),
}

/// Where the reading of a mail is.
#[derive(Default)]
pub(super) struct Mime {
    /// The header that is read now, when a header is read.
    head: Option<Head>,
    /// The header that goes on in the next line, as one line.
    pending: Vec<u8>,
    /// The boundaries of the parts that are open, the outer one first.
    boundaries: Vec<Vec<u8>>,
    body: Option<Body>,
    has_dn: bool,
}

fn value<'line>(line: &'line [u8], name: &[u8]) -> Option<&'line [u8]> {
    let start = line.get(..name.len())?;
    start
        .eq_ignore_ascii_case(name)
        .then(|| &line[name.len()..])
}

/// What a content type of a picture, sound, film or font is called.
pub(crate) fn media(kind: &[u8]) -> Option<&'static str> {
    let kind = kind.trim_ascii().to_ascii_lowercase();
    let is = |start: &[u8]| kind.starts_with(start);
    if is(b"image/") {
        Some("picture")
    } else if is(b"audio/") {
        Some("sound")
    } else if is(b"video/") {
        Some("film")
    } else if is(b"font/") || is(b"application/font") || is(b"application/x-font") {
        Some("font")
    } else {
        None
    }
}

impl Mime {
    /// Whether the line that comes next is quoted-printable.
    pub(super) fn in_quoted(&self) -> bool {
        self.body == Some(Body::Quoted)
    }

    /// The start of a file is the start of a mail.
    pub(super) fn new() -> Self {
        Self {
            head: Some(Head::default()),
            body: Some(Body::Plain),
            ..Self::default()
        }
    }

    pub(super) fn line(&mut self, line: &[u8]) -> Effect {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.starts_with(b"From ") {
            // The next mail of a mailbox.
            *self = Self {
                has_dn: self.has_dn,
                ..Self::new()
            };
            return Effect::Nothing;
        }
        if self.head.is_some() {
            self.header(line)
        } else {
            self.in_body(line);
            Effect::Nothing
        }
    }

    fn in_body(&mut self, line: &[u8]) {
        let Some(rest) = line.strip_prefix(b"--") else {
            return;
        };
        let rest = rest.trim_ascii_end();
        for (at, boundary) in self.boundaries.iter().enumerate().rev() {
            if rest == boundary.as_slice() {
                self.boundaries.truncate(at + 1);
                self.body = Some(Body::Plain);
                self.head = Some(Head::default());
                return;
            }
            if rest.strip_suffix(b"--") == Some(boundary.as_slice()) {
                self.boundaries.truncate(at);
                self.body = Some(Body::Plain);
                return;
            }
        }
    }

    fn header(&mut self, line: &[u8]) -> Effect {
        if line.is_empty() {
            self.take_pending();
            let head = self.head.take().unwrap_or_default();
            self.body = Some(if head.is_quoted {
                Body::Quoted
            } else {
                Body::Plain
            });
            if let Some(boundary) = head.boundary {
                self.boundaries.push(boundary);
                self.body = Some(Body::Plain);
            }
            if head.kind.starts_with(b"message/") {
                self.head = Some(Head::default());
                self.body = Some(Body::Plain);
            }
            if head.is_base64 {
                return media(&head.kind).map_or(Effect::Encoded, Effect::Media);
            }
        } else if matches!(line.first(), Some(b' ' | b'\t')) {
            self.pending.push(b' ');
            self.pending.extend_from_slice(line.trim_ascii());
        } else {
            self.take_pending();
            self.pending.extend_from_slice(line);
        }
        Effect::Nothing
    }

    /// Reads the header that is whole now.
    fn take_pending(&mut self) {
        let line = std::mem::take(&mut self.pending);
        let Some(head) = &mut self.head else {
            return;
        };
        if let Some(kind) = value(&line, b"content-type:") {
            let kind = kind.to_ascii_lowercase();
            let end = kind
                .iter()
                .position(|byte| *byte == b';')
                .unwrap_or(kind.len());
            head.kind = kind[..end].trim_ascii().to_vec();
            head.boundary = boundary(&line);
        } else if let Some(how) = value(&line, b"content-transfer-encoding:") {
            let how = how.trim_ascii().to_ascii_lowercase();
            head.is_base64 = how == b"base64";
            head.is_quoted = how == b"quoted-printable";
        }
    }

    /// Whether the line is a value of LDIF in base64, which has a `dn` before it.
    pub(super) fn is_ldif_value(&mut self, line: &[u8]) -> bool {
        if line.len() > 3 && line[..3].eq_ignore_ascii_case(b"dn:") {
            self.has_dn = true;
        }
        let name = line
            .iter()
            .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b';'))
            .count();
        let Some(value) = line[name..].strip_prefix(b":: ") else {
            return false;
        };
        let value = value.trim_ascii();
        self.has_dn
            && name > 0
            && value.len() >= 8
            && value.len() % 4 == 0
            && value
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
    }
}

/// The boundary that a content type names.
fn boundary(line: &[u8]) -> Option<Vec<u8>> {
    let lower = line.to_ascii_lowercase();
    let at = memchr::memmem::find(&lower, b"boundary=")? + 9;
    let rest = &line[at..];
    let value = match rest.first()? {
        b'"' => rest[1..].split(|byte| *byte == b'"').next()?,
        _ => rest
            .split(|byte| *byte == b';' || byte.is_ascii_whitespace())
            .next()?,
    };
    Some(value.to_vec())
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
