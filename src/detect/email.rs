//! Mail addresses.

use std::collections::HashSet;
use std::sync::LazyLock;

use super::example::is_example_domain;
use super::{Hit, Line, Sink, Strength};
use crate::kind::Kind;
use crate::label::{self, Label};

const LONGEST_LOCAL: usize = 64;
const LONGEST_DOMAIN: usize = 253;

/// The top level domains, from the list of IANA.
static DOMAINS: LazyLock<HashSet<&str>> =
    LazyLock::new(|| include_str!("domains.txt").split_whitespace().collect());

/// Mailboxes of an organization or of nobody, and not of a person.
const ROLES: &[&str] = &[
    "abuse",
    "accounts",
    "admin",
    "administrator",
    "alert",
    "alerts",
    "billing",
    "bounce",
    "bounces",
    "careers",
    "contact",
    "daemon",
    "dev",
    "devnull",
    "donotreply",
    "enquiries",
    "feedback",
    "git",
    "hello",
    "help",
    "helpdesk",
    "hostmaster",
    "hr",
    "info",
    "invoice",
    "it",
    "jobs",
    "legal",
    "mailer",
    "mailer-daemon",
    "marketing",
    "news",
    "newsletter",
    "nobody",
    "noc",
    "no-reply",
    "no_reply",
    "noreply",
    "notification",
    "notifications",
    "office",
    "ops",
    "postmaster",
    "press",
    "privacy",
    "root",
    "sales",
    "security",
    "service",
    "services",
    "staff",
    "support",
    "team",
    "webmaster",
    "www",
    "www-data",
    // What manuals write in the place of a name.
    "user",
    "username",
    "you",
    "your-name",
    "yourname",
    "name",
    "email",
    "mail",
    "test",
    "example",
    "someone",
    "foo",
    "bar",
    "john.doe",
    "jane.doe",
    "johndoe",
    "janedoe",
    "john",
    "jane",
    "alice",
    "bob",
];

/// Words in front of the address of somebody who wants to be known.
const AUTHORS: &[&str] = &[
    "author",
    "authored",
    "authors",
    "maintainer",
    "maintainers",
    "maintained",
    "contributor",
    "contributors",
    "copyright",
    "signed-off-by",
    "co-authored-by",
    "reviewed-by",
    "acked-by",
    "tested-by",
    "reported-by",
    "@author",
    "packager",
    "vendor",
    "license",
    "licence",
    "(c)",
];

/// What messages are numbered with, written like an address.
const MESSAGES: &[&str] = &[
    "message-id",
    "message_id",
    "messageid",
    "msgid",
    "msg-id",
    "msg_id",
    "content-id",
    "references",
    "in-reply-to",
    "in_reply_to",
    "cid",
];

fn is_local(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"._%+'-!#$*=?^~".contains(&byte) || byte >= 0x80
}

fn is_domain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'.' || byte >= 0x80
}

impl Line<'_> {
    /// Looks at the sign at `at`, which is `width` long, and returns where to go
    /// on.
    pub(super) fn email(&mut self, at: usize, width: usize, sink: &mut impl Sink) -> usize {
        let after = at + width;
        if !self.kinds.has(Kind::Email) {
            return after;
        }
        let text = self.text;
        let local = text[..at]
            .iter()
            .rev()
            .take(LONGEST_LOCAL + 1)
            .take_while(|byte| is_local(**byte))
            .count();
        let mut start = at - local;
        // A key, a quote or a sign in front of an address does not belong to it.
        if let Some(sign) = text[start..at]
            .iter()
            .rposition(|byte| b"='?#*!".contains(byte))
        {
            start += sign + 1;
        }
        while matches!(&text[start..at], [b'%', high, low, ..] if high.is_ascii_hexdigit() && low.is_ascii_hexdigit())
        {
            start += 3;
        }
        // A letter of several bytes can be cut by the longest length.
        while start < at && (b".-+$^~".contains(&text[start]) || text[start] & 0xc0 == 0x80) {
            start += 1;
        }
        let length = text[after..]
            .iter()
            .take(LONGEST_DOMAIN + 1)
            .take_while(|byte| is_domain(**byte))
            .count();
        let mut end = after + length;
        while end > after && !text[end - 1].is_ascii_alphanumeric() && text[end - 1] < 0x80 {
            end -= 1;
        }
        let Some(strength) = self.judge(start, at, after, end) else {
            return after;
        };
        sink.hit(Hit {
            kind: Kind::Email,
            start,
            end,
            strength,
        });
        end
    }

    fn judge(&mut self, start: usize, at: usize, after: usize, end: usize) -> Option<Strength> {
        let local = &self.text[start..at];
        if local.is_empty() || local.len() > LONGEST_LOCAL || local.ends_with(b".") {
            return None;
        }
        let domain = String::from_utf8_lossy(&self.text[after..end]).to_ascii_lowercase();
        let (name, top) = domain.rsplit_once('.')?;
        let is_known = top.starts_with("xn--") || !top.is_ascii() || DOMAINS.contains(top);
        let labels_fit = name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
        });
        if !labels_fit {
            return None;
        }
        if is_example_domain(&domain) {
            return Some(Strength::Example);
        }
        if !is_known
            || self.is_sign_in(start)
            || self.text[end..].starts_with(b":") && local == b"git"
        {
            return None;
        }
        let local = String::from_utf8_lossy(local).to_ascii_lowercase();
        let has_letter = local
            .bytes()
            .any(|byte| byte.is_ascii_alphabetic() || byte >= 0x80);
        let is_file = matches!(
            top,
            "zip" | "mov" | "sh" | "py" | "rs" | "pl" | "md" | "so" | "app" | "cc"
        ) && !self.context.is_cell;
        if ROLES.contains(&local.as_str()) || self.context.names_authors || is_file || !has_letter {
            return Some(Strength::Possible);
        }
        let before = String::from_utf8_lossy(&self.text[start.saturating_sub(200)..start])
            .to_ascii_lowercase();
        let owner = before.trim_end_matches(|sign: char| " =:<\"'([".contains(sign));
        if MESSAGES.iter().any(|word| owner.ends_with(word)) {
            return Some(Strength::Possible);
        }
        if AUTHORS.iter().any(|word| before.contains(word)) {
            return Some(Strength::Possible);
        }
        let labelled = matches!(label::before(self.text, start).or(self.context.label), Label::Is(kinds) if kinds.has(Kind::Email));
        let digits = local.bytes().filter(u8::is_ascii_digit).count();
        let is_made = local.len() >= 16 && digits * 4 >= local.len();
        if labelled || !is_made && (self.context.is_cell || self.has_time()) {
            Some(Strength::Sure)
        } else {
            Some(Strength::Possible)
        }
    }

    /// Whether this is the password in `scheme://name:password@host`, or the name.
    fn is_sign_in(&self, start: usize) -> bool {
        let before = &self.text[start.saturating_sub(100)..start];
        let word = before
            .iter()
            .rposition(|byte| b" \t\"'<>(),".contains(byte))
            .map_or(before, |space| &before[space + 1..]);
        let scheme = word.windows(3).rposition(|part| part == b"://");
        scheme.is_some_and(|scheme| !word[scheme + 3..].iter().any(|byte| b"/?#".contains(byte)))
    }
}
