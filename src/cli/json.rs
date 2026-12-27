//! The result as one JSON object for each line.

use std::io::{self, Write};

use serde_json::{Map, Value, json};

use super::output::Output;
use super::scan::{Format, Judged, Total};
use crate::finding::{Certainty, Place, Reason};
use crate::open::Name;
use crate::shown::shown;

pub(super) struct Json {
    out: Output,
    quiet: bool,
}

impl Json {
    pub(super) fn new(out: Output, quiet: bool) -> Self {
        Self { out, quiet }
    }

    fn line(&mut self, object: Map<String, Value>) -> io::Result<()> {
        writeln!(self.out, "{}", Value::Object(object))
    }
}

fn object(kind: &str, name: &Name) -> Map<String, Value> {
    let mut object = Map::new();
    object.insert("type".into(), kind.into());
    object.insert("path".into(), name.shown().into());
    if name.is_masked() {
        object.insert("path_masked".into(), true.into());
    }
    if let Some(commit) = &name.commit {
        object.insert(
            "commit".into(),
            json!({"id": &*commit.id, "known": commit.is_known}),
        );
    }
    object
}

pub(super) fn certainty(certainty: Certainty) -> &'static str {
    match certainty {
        Certainty::Sure => "sure",
        Certainty::Possible => "possible",
    }
}

impl Format for Json {
    fn findings(&mut self, name: &Name, findings: &[Judged]) -> io::Result<()> {
        for judged in findings {
            let finding = &judged.finding;
            let mut line = object("finding", name);
            line.insert("place".into(), finding.place.shown().into());
            if let Place::Column {
                table,
                name,
                number,
            } = &finding.place
            {
                if let Some(table) = table {
                    line.insert("table".into(), shown(table.as_bytes()).into());
                }
                line.insert("column".into(), (*number).into());
                if let Some(name) = name {
                    line.insert("column_name".into(), shown(name.as_bytes()).into());
                }
            }
            line.insert("kind".into(), finding.kind.id().into());
            line.insert("title".into(), finding.kind.title().into());
            line.insert("certainty".into(), certainty(finding.certainty).into());
            line.insert("values".into(), finding.values.into());
            if finding.place != Place::Name {
                line.insert("rows".into(), finding.rows.into());
                line.insert("lines".into(), finding.lines.clone().into());
            }
            if !matches!(finding.place, Place::Column { .. }) {
                line.insert("character".into(), finding.character.into());
            }
            if name.commit.is_some() {
                line.insert("versions".into(), finding.versions.into());
            }
            line.insert("accepted".into(), judged.is_accepted.into());
            self.line(line)?;
        }
        Ok(())
    }

    fn unread(&mut self, name: &Name, reason: &Reason) -> io::Result<()> {
        let mut line = object("not_read", name);
        line.insert("reason".into(), reason.id().into());
        line.insert("message".into(), reason.to_string().into());
        self.line(line)
    }

    fn end(mut self: Box<Self>, total: &Total) -> io::Result<()> {
        if !self.quiet {
            let media: Map<String, Value> = total
                .media
                .iter()
                .map(|(what, count)| ((*what).into(), (*count).into()))
                .collect();
            let summary = json!({
                "type": "summary",
                "version": env!("CARGO_PKG_VERSION"),
                "files": total.files,
                "bytes": total.bytes,
                "sure": total.sure,
                "possible": total.possible,
                "accepted": total.accepted,
                "examples": total.examples,
                "not_read": total.not_read,
                "media": media,
                "excluded": total.passed.excluded,
                "histories": total.histories,
                "histories_shallow": total.shallow,
                "histories_left_out": total.passed.histories,
                "links": total.passed.links,
                "devices": total.passed.devices + total.passed.kernel,
                "complete": total.not_read == 0,
            });
            writeln!(self.out, "{summary}")?;
        }
        self.out.finish()
    }
}
