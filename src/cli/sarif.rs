//! The result as SARIF 2.1.0, which code hosts and editors read.

use std::fmt::Write as _;
use std::io::{self, Write};

use serde_json::{Value, json};

use super::json::certainty;
use super::output::Output;
use super::scan::{Format, Judged, Total};
use crate::finding::{Certainty, Place, Reason};
use crate::kind::Kind;
use crate::open::Name;
use crate::shown::shown;

pub(super) struct Sarif {
    out: Output,
    results: Vec<Value>,
    unread: Vec<Value>,
}

impl Sarif {
    pub(super) fn new(out: Output) -> Self {
        Self {
            out,
            results: Vec::new(),
            unread: Vec::new(),
        }
    }
}

/// The place on the disk as an address, and what is inside that file.
fn location(name: &Name) -> (String, Option<String>) {
    let file = Name::new(name.file.clone()).shown().replace('\\', "/");
    let path = file.strip_prefix("./").unwrap_or(&file);
    let mut address = String::new();
    if path.starts_with('/') {
        address.push_str("file://");
    }
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~*".contains(&byte) {
            address.push(char::from(byte));
        } else {
            let _ = write!(address, "%{byte:02X}");
        }
    }
    let whole = name.shown();
    let inside = whole
        .strip_prefix(&file)
        .filter(|inside| !inside.is_empty());
    let commit = name
        .commit
        .as_ref()
        .map(|commit| format!(" in {}", commit.id));
    let inside = match (inside, commit) {
        (None, None) => None,
        (inside, commit) => Some(format!(
            "{}{}",
            inside.unwrap_or_default(),
            commit.unwrap_or_default()
        )),
    };
    (address, inside)
}

impl Format for Sarif {
    fn findings(&mut self, name: &Name, findings: &[Judged]) -> io::Result<()> {
        let (address, inside) = location(name);
        for judged in findings {
            let finding = &judged.finding;
            let place = finding.place.shown();
            let title = if finding.values == 1 {
                finding.kind.title()
            } else {
                finding.kind.titles()
            };
            let possibly = if finding.certainty == Certainty::Possible {
                "possibly "
            } else {
                ""
            };
            let mut message = format!("{possibly}{} {title} in {place}", finding.values);
            if let Some(inside) = &inside {
                let _ = write!(
                    message,
                    " of {}",
                    inside.trim_start_matches("!/").trim_start()
                );
            }
            let mut physical = json!({"artifactLocation": {"uri": address}});
            // A line inside an archive is not one of the archive.
            if let (None, Some(line)) = (
                &inside,
                finding
                    .lines
                    .first()
                    .filter(|_| finding.place != Place::Name),
            ) {
                physical["region"] = json!({"startLine": line});
            }
            let mut result = json!({
                "ruleId": finding.kind.id(),
                "level": if finding.certainty == Certainty::Sure { "error" } else { "note" },
                "message": {"text": message},
                "locations": [{"physicalLocation": physical}],
                "partialFingerprints": {
                    "place/v1": format!("{}|{}|{place}|{}", finding.kind.id(), shown(&name.raw()), certainty(finding.certainty)),
                },
            });
            if judged.is_accepted {
                result["suppressions"] = json!([{"kind": "external"}]);
            }
            self.results.push(result);
        }
        Ok(())
    }

    fn unread(&mut self, name: &Name, reason: &Reason) -> io::Result<()> {
        let (address, _) = location(name);
        self.unread.push(json!({
            "level": "warning",
            "message": {"text": format!("{} was not read: {reason}", name.shown())},
            "locations": [{"physicalLocation": {"artifactLocation": {"uri": address}}}],
        }));
        Ok(())
    }

    fn end(mut self: Box<Self>, _: &Total) -> io::Result<()> {
        let rules: Vec<Value> = Kind::ALL
            .iter()
            .map(|kind| json!({"id": kind.id(), "name": kind.title(), "shortDescription": {"text": kind.title()}}))
            .collect();
        let document = json!({
            "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
            "version": "2.1.0",
            "runs": [{
                "tool": {"driver": {
                    "name": "personsweep",
                    "version": env!("CARGO_PKG_VERSION"),
                    "informationUri": env!("CARGO_PKG_REPOSITORY"),
                    "rules": rules,
                }},
                "invocations": [{
                    "executionSuccessful": self.unread.is_empty(),
                    "toolExecutionNotifications": self.unread,
                }],
                "results": self.results,
            }],
        });
        writeln!(self.out, "{document}")?;
        self.out.finish()
    }
}
