//! `personsweep scan`.

use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::thread;

use globset::{Glob, GlobSet, GlobSetBuilder};

use super::json::Json;
use super::output::Output;
use super::sarif::Sarif;
use super::text::Text;
use super::{FOUND, Failure, Scan, UNFINISHED, complain};
use crate::accept::Accepted;
use crate::finding::{Certainty, Finding, Reason};
use crate::kind::Kinds;
use crate::memory::Share;
use crate::open::{self, Name, Report, Settings};
use crate::run::{News, Passed, Plan, run as run_plan};

/// More threads than this only wait for the disk.
const MOST_THREADS: usize = 16;

/// What the whole run came to.
#[derive(Debug, Default)]
pub(super) struct Total {
    pub(super) files: u64,
    pub(super) bytes: u64,
    pub(super) sure: u64,
    /// Files with something that is sure.
    pub(super) files_with: u64,
    pub(super) possible: u64,
    pub(super) accepted: u64,
    pub(super) examples: u64,
    pub(super) not_read: u64,
    pub(super) histories: u64,
    pub(super) shallow: u64,
    pub(super) media: Vec<(&'static str, u64)>,
    pub(super) passed: Passed,
}

/// A finding with whether somebody accepted it.
pub(super) struct Judged {
    pub(super) finding: Finding,
    pub(super) is_accepted: bool,
}

/// Writes the result in one of the formats.
pub(super) trait Format {
    fn findings(&mut self, name: &Name, findings: &[Judged]) -> io::Result<()>;
    fn unread(&mut self, name: &Name, reason: &Reason) -> io::Result<()>;
    fn end(self: Box<Self>, total: &Total) -> io::Result<()>;
}

pub(super) fn run(scan: &Scan) -> Result<u8, Failure> {
    let mut accepted = match &scan.accept {
        Some(path) => Accepted::read(path).map_err(|wrong| Failure::Usage(wrong.to_string()))?,
        None => Accepted::default(),
    };
    let kinds = if scan.kinds.is_empty() {
        Kinds::all()
    } else {
        scan.kinds.iter().copied().collect()
    };
    let settings = Settings {
        kinds,
        most_unpacked: scan.max_unpacked,
    };
    let excluded = excluded(&scan.exclude)?;
    let threads = scan.threads.map_or_else(usual_threads, usize::from);
    let out = match &scan.output {
        Some(path) => Output::file(path)?,
        None => Output::stdout(),
    };
    let mut format: Box<dyn Format> = if scan.json {
        Box::new(Json::new(out, scan.quiet))
    } else if scan.sarif {
        Box::new(Sarif::new(out))
    } else {
        Box::new(Text::new(out, scan.quiet, scan.possible))
    };
    let mut unread = Unread::default();
    let mut total = Total::default();
    let is_shown = io::stderr().is_terminal() && !scan.quiet;
    let mut progress = Progress(false);

    let (input, paths): (Vec<_>, Vec<_>) = scan
        .paths
        .iter()
        .cloned()
        .partition(|path| path == Path::new("-"));
    let mut take = |report: Report, total: &mut Total| -> io::Result<()> {
        total.add(&report);
        for (name, findings) in report.findings {
            let judged = findings.into_iter().map(|finding| Judged {
                is_accepted: accepted.accepts(&name, &finding),
                finding,
            });
            let judged: Vec<Judged> = judged.collect();
            total.judge(&judged);
            let listed =
                |judged: &Judged| scan.possible || judged.finding.certainty == Certainty::Sure;
            let listed: Vec<Judged> = judged.into_iter().filter(listed).collect();
            if !listed.is_empty() {
                format.findings(&name, &listed)?;
            }
        }
        for (name, reason) in report.unread {
            format.unread(&name, &reason)?;
            unread.add(&name, &reason);
        }
        Ok(())
    };
    if !input.is_empty() {
        let name = Name::new(Path::new("-"));
        let mut report = open::read_stream(
            &name,
            &mut io::stdin().lock(),
            0,
            settings,
            Share::default(),
        );
        report.resolve(|_| false);
        take(report, &mut total)?;
    }
    let plan = Plan {
        paths: &paths,
        excluded: &excluded,
        settings,
        threads,
        reads_history: !scan.no_history,
    };
    total.passed = run_plan(&plan, |news| match news {
        News::Report(report) => {
            progress.clear();
            take(report, &mut total)
        }
        News::Progress { files, bytes } => {
            if is_shown {
                progress.show(files, bytes);
            }
            Ok(())
        }
    })?;
    progress.clear();
    format.end(&total)?;
    unread.tell(scan.verbose);
    tell_stale(&accepted);
    let is_found = total.sure > 0 || scan.possible && total.possible > 0;
    Ok(match (is_found, total.not_read) {
        (true, _) => FOUND,
        (false, 0) => 0,
        (false, _) => UNFINISHED,
    })
}

fn usual_threads() -> usize {
    thread::available_parallelism()
        .map_or(4, usize::from)
        .min(MOST_THREADS)
}

fn excluded(patterns: &[String]) -> Result<GlobSet, Failure> {
    let wrong = |_| Failure::Usage("--exclude has something that is not a pattern".to_owned());
    let mut set = GlobSetBuilder::new();
    for pattern in patterns {
        let pattern = pattern.trim_end_matches('/');
        set.add(Glob::new(pattern).map_err(wrong)?);
        set.add(Glob::new(&format!("**/{pattern}")).map_err(wrong)?);
    }
    set.build().map_err(wrong)
}

fn tell_stale(accepted: &Accepted) {
    let list = |numbers: &[usize]| {
        let numbers: Vec<String> = numbers.iter().map(usize::to_string).collect();
        numbers.join(", ")
    };
    let (unused, over) = accepted.stale();
    if !unused.is_empty() {
        complain(&format!(
            "accepted findings that fit nothing: {}",
            list(&unused)
        ));
    }
    if !over.is_empty() {
        complain(&format!(
            "accepted findings whose date has passed: {}",
            list(&over)
        ));
    }
}

impl Total {
    fn add(&mut self, report: &Report) {
        self.files += report.files;
        self.bytes += report.bytes;
        self.examples += report.examples;
        self.histories += report.histories;
        self.shallow += report.shallow;
        self.not_read += report.unread.len() as u64;
        for (what, count) in &report.media {
            match self.media.iter_mut().find(|(known, _)| known == what) {
                Some((_, sum)) => *sum += count,
                None => self.media.push((what, *count)),
            }
        }
    }

    fn judge(&mut self, findings: &[Judged]) {
        let mut has_sure = false;
        for judged in findings {
            let values = judged.finding.values;
            match (judged.is_accepted, judged.finding.certainty) {
                (true, _) => self.accepted += values,
                (_, Certainty::Sure) => {
                    self.sure += values;
                    has_sure = true;
                }
                (_, Certainty::Possible) => self.possible += values,
            }
        }
        self.files_with += u64::from(has_sure);
    }
}

/// What was not read, by reason.
#[derive(Default)]
struct Unread(Vec<(String, Vec<String>)>);

impl Unread {
    fn add(&mut self, name: &Name, reason: &Reason) {
        let reason = reason.to_string();
        let mut path = name.shown();
        if let Some(commit) = &name.commit {
            path = format!("{path} in {}", commit.id);
        }
        match self.0.iter_mut().find(|(known, _)| *known == reason) {
            Some((_, names)) => names.push(path),
            None => self.0.push((reason, vec![path])),
        }
    }

    /// Names all of it, or the first of each reason and how many there are.
    fn tell(&self, all: bool) {
        const FIRST: usize = 5;
        if self.0.is_empty() {
            return;
        }
        let mut stderr = io::stderr().lock();
        let _ = writeln!(stderr, "Not read:");
        for (reason, names) in &self.0 {
            let _ = writeln!(stderr, "  {reason}");
            let shown = if all || names.len() <= FIRST + 1 {
                names.len()
            } else {
                FIRST
            };
            for name in &names[..shown] {
                let _ = writeln!(stderr, "    {name}");
            }
            if shown < names.len() {
                let _ = writeln!(
                    stderr,
                    "    and {} others. --verbose names them",
                    names.len() - shown
                );
            }
        }
    }
}

/// A line on the terminal that is written again and again.
struct Progress(bool);

impl Progress {
    fn show(&mut self, files: u64, bytes: u64) {
        let mut stderr = io::stderr().lock();
        let _ = write!(
            stderr,
            "\r\x1b[K{}, {}",
            super::count(files, "file", "files"),
            size(bytes)
        );
        let _ = stderr.flush();
        self.0 = true;
    }

    fn clear(&mut self) {
        if self.0 {
            let mut stderr = io::stderr().lock();
            let _ = write!(stderr, "\r\x1b[K");
            let _ = stderr.flush();
            self.0 = false;
        }
    }
}

/// A size for people.
pub(super) fn size(bytes: u64) -> String {
    let mut value = bytes;
    for unit in ["bytes", "KB", "MB", "GB"] {
        if value < 10_000 || unit == "GB" {
            return format!("{value} {unit}");
        }
        value /= 1000;
    }
    format!("{value} GB")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_short() {
        assert_eq!(size(999), "999 bytes");
        assert_eq!(size(12_345), "12 KB");
        assert_eq!(size(12_345_678), "12 MB");
        assert_eq!(size(1_234_567_890_123), "1234 GB");
    }
}
