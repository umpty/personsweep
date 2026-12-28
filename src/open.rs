//! Opens a file, and everything inside it: compressed files, archives, and
//! archives inside archives.

mod bzip2;
mod format;
mod tar;
mod unpack;
mod zip;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Cursor, Read, Seek};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use self::format::{Format, SAMPLE};
use self::unpack::Unpacked;
use self::zip::Checked;
use crate::detect::{self, Context};
use crate::finding::{Finding, Place, Position, Reason, Slot, Tally};
use crate::kind::Kinds;
use crate::text::{self, Document, Encoding, Outcome, Reader, Utf8};
use crate::window::Window;

/// How deep archives inside archives are opened.
const DEEPEST: usize = 32;
/// The stack of a thread that opens archives inside archives.
pub(crate) const STACK: usize = 16 << 20;
/// The largest zip archive inside another one, which has to be held in memory.
const LARGEST_INNER: u64 = 256 << 20;
/// What a small file can always unpack to.
const LEAST_BUDGET: u64 = 1 << 30;
/// How many times its own size a file can unpack to. Text goes to some hundred.
const MOST_GROWTH: u64 = 1000;

/// The name of a file, and of the files in it that lead to the one that is meant.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Name {
    pub file: Arc<Path>,
    /// The commit that brought it, for a file in the history of a repository.
    pub commit: Option<Commit>,
    pub inside: Vec<Arc<[u8]>>,
}

/// Where a version of a file was first seen.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Commit {
    /// The path in the repository. Nothing for a message, and for content that no
    /// commit has any more.
    pub path: Option<Arc<[u8]>>,
    /// The commit in hexadecimal, or the object when no commit has it.
    pub id: Arc<str>,
    pub is_known: bool,
}

impl Name {
    pub(crate) fn new(file: impl Into<Arc<Path>>) -> Self {
        Self {
            file: file.into(),
            commit: None,
            inside: Vec::new(),
        }
    }

    fn enter(&self, member: &[u8]) -> Self {
        let mut name = self.clone();
        name.inside.push(Arc::from(member));
        name
    }

    /// The last part, which says what the file is.
    fn last(&self) -> Vec<u8> {
        let path = self
            .commit
            .as_ref()
            .and_then(|commit| commit.path.as_deref());
        match (self.inside.last(), path) {
            (Some(member), _) => member.to_vec(),
            (None, Some(path)) => path.to_vec(),
            (None, None) => self.file.as_os_str().as_encoded_bytes().to_vec(),
        }
    }
}

/// What came out of one file and everything in it.
#[derive(Debug, Default)]
pub(crate) struct Report {
    pub findings: Vec<(Name, Vec<Finding>)>,
    pub unread: Vec<(Name, Reason)>,
    /// Pictures and the like, which are counted.
    pub media: BTreeMap<&'static str, u64>,
    pub examples: u64,
    pub files: u64,
    pub bytes: u64,
    /// Repositories whose history was read.
    pub histories: u64,
    /// Those of which only the last part is there.
    pub shallow: u64,
}

impl Report {
    /// Adds the numbers of another one, and not what was found.
    pub(crate) fn add_counts(&mut self, other: &Self) {
        for (what, count) in &other.media {
            *self.media.entry(what).or_default() += count;
        }
        self.examples += other.examples;
        self.files += other.files;
        self.bytes += other.bytes;
        self.histories += other.histories;
        self.shallow += other.shallow;
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Settings {
    pub kinds: Kinds,
    /// How much one file can unpack to, or nothing for the usual limit.
    pub most_unpacked: Option<u64>,
}

/// How much a file can still unpack to.
struct Budget(Cell<Option<u64>>);

impl Budget {
    fn is_spent(&self) -> bool {
        self.0.get().is_none()
    }

    fn take(&self, count: usize) -> io::Result<()> {
        let left = self.0.get().and_then(|left| left.checked_sub(count as u64));
        self.0.set(left);
        left.map(|_| ())
            .ok_or_else(|| io::ErrorKind::QuotaExceeded.into())
    }
}

/// Bytes that were read or unpacked until now by all threads, for the progress.
pub(crate) static DONE: AtomicU64 = AtomicU64::new(0);

/// Counts what comes from the disk for the progress.
struct FromDisk<'file>(&'file File);

impl Read for FromDisk<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let count = self.0.read(into)?;
        DONE.fetch_add(count as u64, Ordering::Relaxed);
        Ok(count)
    }
}

struct Metered<'budget, R> {
    inner: R,
    budget: &'budget Budget,
}

impl<R: Read> Read for Metered<'_, R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(into)?;
        self.budget.take(count)?;
        DONE.fetch_add(count as u64, Ordering::Relaxed);
        Ok(count)
    }
}

/// Reads one file and all that is in it.
pub(crate) fn read(name: &Name, file: &File, size: u64, settings: Settings) -> Report {
    // A file that grows is read up to where it was. Those of the kernel say zero.
    let length = if size == 0 { u64::MAX } else { size };
    let mut opener = Opener::new(settings, size);
    opener.name(name);
    let mut window = Window::new(FromDisk(file).take(length));
    let is_zip = window
        .peek(SAMPLE)
        .is_ok_and(|sample| Format::of(sample) == Format::Zip);
    if is_zip
        && let Ok(length) = (&*file).seek(io::SeekFrom::End(0))
        && length > 0
    {
        opener.zip(name, &mut &*file, 0);
    } else {
        opener.stream(name, Window::new(&mut window as &mut dyn Read), 0);
    }
    opener.report.bytes += size;
    opener.report
}

/// Reads content that is not a file of its own, such as the standard input or
/// one version of a file in a repository.
pub(crate) fn read_stream(
    name: &Name,
    content: &mut dyn Read,
    size: u64,
    settings: Settings,
) -> Report {
    let mut opener = Opener::new(settings, size);
    opener.name(name);
    let mut counted = Counted(content, 0);
    opener.stream(name, Window::new(&mut counted as &mut dyn Read), 0);
    opener.report.bytes += counted.1;
    opener.report
}

struct Counted<'content>(&'content mut dyn Read, u64);

impl Read for Counted<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let count = self.0.read(into)?;
        self.1 += count as u64;
        Ok(count)
    }
}

/// What a file is by its start, when it is read as text.
#[derive(Clone, Copy)]
enum Expected {
    Text,
    /// Plain strings, and between them bytes that belong to the format.
    Strings,
    Anything,
}

struct Opener {
    settings: Settings,
    budget: Rc<Budget>,
    report: Report,
}

impl Opener {
    fn new(settings: Settings, size: u64) -> Self {
        let usual = size.saturating_mul(MOST_GROWTH).max(LEAST_BUDGET);
        let budget = settings.most_unpacked.unwrap_or(usual);
        Self {
            settings,
            budget: Rc::new(Budget(Cell::new(Some(budget)))),
            report: Report::default(),
        }
    }

    fn found(&mut self, name: &Name, tally: Tally) {
        self.report.examples += tally.examples();
        let findings = tally.findings();
        if !findings.is_empty() {
            self.report.findings.push((name.clone(), findings));
        }
    }

    fn unread(&mut self, name: &Name, reason: Reason) {
        self.report.unread.push((name.clone(), reason));
    }

    fn failed(&mut self, name: &Name, error: &io::Error) {
        let reason = if self.budget.is_spent() {
            Reason::TooMuch
        } else if error.raw_os_error().is_some() {
            Reason::Failed(error.to_string())
        } else if error.kind() == io::ErrorKind::OutOfMemory {
            Reason::Format("compressed in a way that takes more than 128 MiB of memory")
        } else {
            Reason::Damaged
        };
        self.unread(name, reason);
    }

    /// Looks for values in the name of a file itself.
    fn name(&mut self, name: &Name) {
        let (mut tally, slot) = (Tally::default(), Slot::default());
        let path = name.last();
        let part = path
            .rsplit(|byte| *byte == b'/' || cfg!(windows) && *byte == b'\\')
            .next()
            .unwrap_or(&path);
        let mut at = tally.at(&Place::Name, &slot, Position::default());
        detect::scan(part, self.settings.kinds, Context::NAME, &mut at);
        self.found(name, tally);
    }

    /// Reads what comes out of a file, whatever it is.
    fn stream(&mut self, name: &Name, mut window: Window<&mut dyn Read>, depth: usize) {
        let format = match window.peek(SAMPLE) {
            Ok(sample) => Format::of(sample),
            Err(error) => return self.failed(name, &error),
        };
        if depth >= DEEPEST
            && matches!(
                format,
                Format::Gzip
                    | Format::Bzip2
                    | Format::Xz
                    | Format::Zstd
                    | Format::Zip
                    | Format::Tar
            )
        {
            return self.unread(name, Reason::TooDeep);
        }
        match format {
            Format::Text
                if name
                    .inside
                    .last()
                    .is_some_and(|member| text::is_document(member)) =>
            {
                self.text(name, Window::new(Document::new(window)), Expected::Text);
            }
            Format::Text => self.text(name, window, Expected::Text),
            Format::Strings => self.text(name, window, Expected::Strings),
            Format::Unknown => self.text(name, window, Expected::Anything),
            Format::Wide(encoding) => self.wide(name, window, encoding),
            Format::Gzip | Format::Bzip2 | Format::Xz | Format::Zstd => {
                let budget = Rc::clone(&self.budget);
                let mut unpacked = Metered {
                    inner: Unpacked::new(window),
                    budget: &budget,
                };
                self.stream(name, Window::new(&mut unpacked as &mut dyn Read), depth + 1);
            }
            Format::Zip => self.inner_zip(name, window, depth),
            Format::Tar => self.tar(name, window, depth),
            Format::Closed(what) => self.unread(name, Reason::Format(what)),
            Format::Media(what) => {
                *self.report.media.entry(what).or_default() += 1;
                self.report.files += 1;
            }
        }
    }

    fn text(&mut self, name: &Name, window: Window<impl Read>, expected: Expected) {
        let mut tally = Tally::default();
        let kinds = self.settings.kinds;
        let context = Context {
            names_authors: names_authors(name),
            // The cells of a spreadsheet are kept as text.
            is_cell: name
                .inside
                .last()
                .is_some_and(|member| text::is_sheet(member)),
            ..Context::TEXT
        };
        let result = Reader::new(window, kinds, context, &mut tally).read();
        self.found(name, tally);
        self.report.files += 1;
        match result {
            Err(error) => self.failed(name, &error),
            Ok(outcome) => match (expected, outcome) {
                (Expected::Anything, _) => self.unread(name, Reason::Binary),
                (Expected::Text, Outcome::Mixed) => self.unread(name, Reason::TextEnds),
                _ => {}
            },
        }
    }

    fn wide(&mut self, name: &Name, window: Window<&mut dyn Read>, encoding: Encoding) {
        self.text(
            name,
            Window::new(Utf8::new(window, encoding)),
            Expected::Text,
        );
    }

    fn tar(&mut self, name: &Name, mut window: Window<&mut dyn Read>, depth: usize) {
        loop {
            let entry = match tar::next(&mut window) {
                Ok(Some(entry)) => entry,
                Ok(None) => return,
                Err(error) => return self.failed(name, &error),
            };
            let inner = name.enter(&entry.name);
            if !entry.is_file {
                if let Err(error) = tar::finish(&mut window, &entry, 0) {
                    return self.failed(name, &error);
                }
                continue;
            }
            self.name(&inner);
            let mut content = tar::content(&mut window, &entry);
            let before = content.limit();
            self.stream(
                &inner,
                Window::new(&mut content as &mut dyn Read),
                depth + 1,
            );
            let read = before - content.limit();
            if self.budget.is_spent() {
                return self.unread_rest(name);
            }
            if let Err(error) = tar::finish(&mut window, &entry, read) {
                return self.failed(name, &error);
            }
        }
    }

    /// Says once for the whole archive that the limit was reached.
    fn unread_rest(&mut self, name: &Name) {
        self.report
            .unread
            .retain(|(_, reason)| *reason != Reason::TooMuch);
        self.unread(name, Reason::TooMuch);
    }

    /// The list of files is at the end, so all of it has to be in memory.
    fn inner_zip(&mut self, name: &Name, window: Window<&mut dyn Read>, depth: usize) {
        let mut content = Vec::new();
        match window.take(LARGEST_INNER + 1).read_to_end(&mut content) {
            Err(error) => self.failed(name, &error),
            Ok(_) if content.len() as u64 > LARGEST_INNER => self.unread(name, Reason::TooLarge),
            Ok(_) => self.zip(name, &mut Cursor::new(content), depth),
        }
    }

    fn zip(&mut self, name: &Name, archive: &mut (impl Read + Seek), depth: usize) {
        let entries = match zip::entries(archive) {
            Ok(entries) => entries,
            Err(error) => return self.failed(name, &error),
        };
        for entry in entries {
            if entry.is_directory() {
                continue;
            }
            let inner = name.enter(&entry.name);
            self.name(&inner);
            if entry.is_encrypted {
                self.unread(&inner, Reason::Encrypted);
                continue;
            }
            let packed = match entry.open(archive) {
                Ok(packed) => packed,
                Err(error) => {
                    self.failed(&inner, &error);
                    continue;
                }
            };
            let budget = Rc::clone(&self.budget);
            if entry.method == 0 {
                let mut content = Checked::new(packed, &entry);
                self.stream(
                    &inner,
                    Window::new(&mut content as &mut dyn Read),
                    depth + 1,
                );
            } else if let Some(unpacked) = Unpacked::of_method(entry.method, entry.size, packed) {
                let metered = Metered {
                    inner: unpacked,
                    budget: &budget,
                };
                let mut content = Checked::new(metered, &entry);
                self.stream(
                    &inner,
                    Window::new(&mut content as &mut dyn Read),
                    depth + 1,
                );
            } else {
                self.unread(
                    &inner,
                    Reason::Format("compressed in a way that is not known"),
                );
            }
            if self.budget.is_spent() {
                return self.unread_rest(name);
            }
        }
    }
}

/// Files in which the mail addresses are those of the people who made them.
fn names_authors(name: &Name) -> bool {
    const NAMES: [&str; 22] = [
        "package.json",
        "package-lock.json",
        "composer.json",
        "composer.lock",
        "cargo.toml",
        "pyproject.toml",
        "setup.py",
        "setup.cfg",
        "pom.xml",
        "codeowners",
        "authors",
        "contributors",
        "maintainers",
        ".mailmap",
        "metadata",
        "pkg-info",
        "control",
        "changelog",
        "copying",
        "copyright",
        "notice",
        "credits",
    ];
    const STARTS: [&str; 6] = [
        "license",
        "licence",
        "readme",
        "changelog",
        "authors",
        "contributing",
    ];
    let path = name.last();
    let path = String::from_utf8_lossy(&path).to_lowercase();
    if path.split(['/', '\\']).any(|part| part == ".git") {
        return true;
    }
    let last = path.rsplit(['/', '\\']).next().unwrap_or(&path);
    let has_end = |ends: &[&str]| ends.iter().any(|end| last.ends_with(end));
    NAMES.contains(&last)
        || STARTS.iter().any(|start| last.starts_with(start))
        || has_end(&[".gemspec", ".podspec", ".nuspec"])
        || name
            .commit
            .as_ref()
            .is_some_and(|commit| commit.path.is_none() && commit.is_known)
}

#[cfg(test)]
mod tests;
