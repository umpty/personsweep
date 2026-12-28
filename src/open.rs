//! Opens a file, and everything inside it: compressed files, archives, and
//! archives inside archives.

mod bzip2;
mod format;
mod rope;
mod tar;
mod unpack;
mod zip;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::collections::HashSet;
use std::fs::File;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Seek};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use self::format::{Format, SAMPLE};
use self::rope::Rope;
use self::unpack::Unpacked;
use self::zip::Checked;
use crate::detect::{self, Context};
use crate::finding::{Finding, Place, Position, Reason, Slot, Tally};
use crate::kind::Kinds;
use crate::memory::Share;
use crate::text::{self, Document, Reader, Scope, Strings, is_text};
use crate::window::Window;

/// How deep archives inside archives are opened.
const DEEPEST: usize = 32;
/// The stack of a thread that opens archives inside archives.
pub(crate) const STACK: usize = 16 << 20;
/// A longer name in an archive is looked at as one text.
const LONGEST_PATH: usize = 4096;
/// What a small file can always unpack to.
const LEAST_BUDGET: u64 = 256 << 20;
/// How many times its own size a file can unpack to, the most that gzip can do.
const MOST_GROWTH: u64 = 1100;
/// The first line of a file that large content was put elsewhere for.
const POINTER: &[u8] = b"version https://git-lfs.github.com/spec/";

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
    /// Files whose content is kept elsewhere, by the name that it has there.
    pub pointers: Vec<(Name, String)>,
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

    /// Adds another one with all that is in it.
    pub(crate) fn add(&mut self, other: Self) {
        self.add_counts(&other);
        self.findings.extend(other.findings);
        self.unread.extend(other.unread);
        self.pointers.extend(other.pointers);
    }

    /// Names the files whose content is not here.
    pub(crate) fn resolve(&mut self, is_here: impl Fn(&str) -> bool) {
        for (name, id) in std::mem::take(&mut self.pointers) {
            if !name.inside.is_empty() || !is_here(&id) {
                let reason = "only says where Git LFS has the content. git lfs fetch --all gets it";
                self.unread.push((name, Reason::Elsewhere(reason)));
            }
        }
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

/// Opens a file and reads all that is in it.
pub(crate) fn read_file(path: &Path, settings: Settings) -> Report {
    let name = Name::new(path);
    let opened = File::open(path).and_then(|file| {
        let size = file.metadata()?.len();
        Ok((file, size))
    });
    match opened {
        Ok((file, size)) => read(&name, &file, size, settings),
        Err(error) => Report {
            unread: vec![(name, Reason::Failed(error.to_string()))],
            ..Report::default()
        },
    }
}

fn read(name: &Name, file: &File, size: u64, settings: Settings) -> Report {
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

/// Looks at the last part of a name alone, such as that of a directory.
pub(crate) fn read_name(name: &Name, settings: Settings) -> Report {
    let mut opener = Opener::new(settings, 0);
    opener.name(name);
    opener.report
}

/// Whether this is the start of a picture or the like.
pub(crate) fn is_media(sample: &[u8]) -> bool {
    matches!(Format::of(sample), Format::Media(_))
}

/// Reads content that is not a file of its own, such as the standard input or
/// one version of a file in a repository. Its name is not looked at.
pub(crate) fn read_stream(
    name: &Name,
    content: &mut dyn Read,
    size: u64,
    settings: Settings,
    share: Share,
) -> Report {
    let mut opener = Opener::new(settings, size);
    opener.share = share;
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

/// The names of directories that were looked at in one archive.
#[derive(Default)]
struct Directories {
    seen: HashSet<u64>,
    hasher: RandomState,
}

impl Directories {
    /// Those in front of a file that are new.
    fn new_ones<'path>(&mut self, path: &'path [u8]) -> Vec<&'path [u8]> {
        let ends = path
            .iter()
            .enumerate()
            .filter(|(_, byte)| matches!(byte, b'/' | b'\\'));
        let all = ends
            .map(|(end, _)| &path[..end])
            .filter(|directory| !directory.is_empty());
        all.filter(|directory| self.seen.insert(self.hasher.hash_one(directory)))
            .collect()
    }
}

struct Opener {
    settings: Settings,
    budget: Rc<Budget>,
    report: Report,
    share: Share,
    /// The texts of the spreadsheet that is open.
    strings: Strings,
}

impl Opener {
    fn new(settings: Settings, size: u64) -> Self {
        let usual = size.saturating_mul(MOST_GROWTH).max(LEAST_BUDGET);
        let budget = settings.most_unpacked.unwrap_or(usual);
        Self {
            settings,
            budget: Rc::new(Budget(Cell::new(Some(budget)))),
            report: Report::default(),
            share: Share::default(),
            strings: Strings::default(),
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
            Reason::TooLarge
        } else if error.to_string() == zip::FOLLOWED {
            Reason::Format("a zip archive that was not opened, because something follows its end")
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
            .find(|part| !part.is_empty())
            .unwrap_or(&path);
        let mut at = tally.at(&Place::Name, &slot, Position::default());
        detect::scan(part, self.settings.kinds, Context::NAME, &mut at);
        self.found(name, tally);
    }

    /// Looks at the names of the directories in front of a file in an archive.
    fn directories(&mut self, name: &Name, member: &[u8], known: &mut Directories) {
        if member.len() > LONGEST_PATH {
            return self.texts(&name.enter(member), &Place::Name, [member]);
        }
        for directory in known.new_ones(member) {
            self.name(&name.enter(directory));
        }
    }

    /// Reads what comes out of a file, whatever it is.
    fn stream(&mut self, name: &Name, mut window: Window<&mut dyn Read>, depth: usize) {
        if name
            .inside
            .last()
            .is_some_and(|member| format::is_loose_object(member))
        {
            return self.unread(name, Reason::Format(format::OBJECTS));
        }
        let sample = match window.peek(SAMPLE) {
            Ok(sample) => sample,
            Err(error) => return self.failed(name, &error),
        };
        let format = Format::of(sample);
        let is_packed = !matches!(
            format,
            Format::Text(_) | Format::Closed(_) | Format::Media(_)
        );
        if depth >= DEEPEST && is_packed {
            return self.unread(name, Reason::TooDeep);
        }
        match format {
            Format::Text(known) => {
                if let Some(id) = pointer(sample) {
                    self.report.pointers.push((name.clone(), id));
                }
                self.text(name, window, known);
            }
            Format::Gzip | Format::Bzip2 | Format::Xz | Format::Zstd => {
                if let Some(original) = original_name(sample).map(<[u8]>::to_vec) {
                    self.texts(name, &Place::Name, [&original[..]]);
                }
                let budget = Rc::clone(&self.budget);
                let mut unpacked = Metered {
                    inner: Unpacked::new(window, &self.share),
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

    /// Looks at texts that belong to a file and are not its content.
    fn texts<'text>(
        &mut self,
        name: &Name,
        place: &Place,
        texts: impl IntoIterator<Item = &'text [u8]>,
    ) {
        let (mut tally, slot) = (Tally::default(), Slot::default());
        for (row, text) in texts.into_iter().enumerate() {
            let position = Position {
                line: 1,
                row: row as u64,
                character: 0,
            };
            detect::scan(
                text,
                self.settings.kinds,
                Context::TEXT,
                &mut tally.at(place, &slot, position),
            );
        }
        self.found(name, tally);
    }

    fn text(&mut self, name: &Name, mut window: Window<impl Read>, known: u64) {
        let mut tally = Tally::default();
        let kinds = self.settings.kinds;
        let context = Context {
            names_authors: names_authors(name),
            ..Context::TEXT
        };
        let starts_well = window.peek(SAMPLE).is_ok_and(is_text);
        let scope = Scope {
            kinds,
            context,
            tally: &mut tally,
        };
        let result = match name.inside.last().and_then(|member| Document::of(member)) {
            Some(Document::Sheet) => text::read_sheet(window, &mut self.strings, scope),
            Some(Document::Text) => text::read_document(window, scope),
            None => Reader::new(window, known, kinds, context, &mut tally).read(),
        };
        let (encoded, deep) = (tally.encoded, tally.deep);
        for what in std::mem::take(&mut tally.media) {
            *self.report.media.entry(what).or_default() += 1;
        }
        self.found(name, tally);
        self.report.files += 1;
        if encoded {
            self.unread(name, Reason::Encoded);
        }
        if deep {
            self.unread(name, Reason::TooDeep);
        }
        match result {
            Err(error) => self.failed(name, &error),
            Ok(0) => {}
            Ok(_) if starts_well => self.unread(name, Reason::TextEnds),
            Ok(_) => self.unread(name, Reason::Binary),
        }
    }

    fn tar(&mut self, name: &Name, mut window: Window<&mut dyn Read>, depth: usize) {
        let mut directories = Directories::default();
        loop {
            let entry = match tar::next(&mut window) {
                Ok(Some(entry)) => entry,
                Ok(None) => return,
                Err(error) => return self.failed(name, &error),
            };
            let inner = name.enter(&entry.name);
            self.directories(name, &entry.name, &mut directories);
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
            if entry.name == b"toc.dat"
                && matches!(self.report.unread.last(), Some((last, _)) if *last == inner)
            {
                // The names of the columns are only in this list.
                self.report.unread.pop();
                self.unread(name, Reason::Format(format::POSTGRES));
            }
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
    fn inner_zip(&mut self, name: &Name, mut window: Window<&mut dyn Read>, depth: usize) {
        match Rope::read(&mut window, &self.share) {
            Err(error) => self.failed(name, &error),
            Ok(mut content) => self.zip(name, &mut content, depth),
        }
    }

    fn zip(&mut self, name: &Name, archive: &mut (impl Read + Seek), depth: usize) {
        let list = match zip::list(archive, &self.share) {
            Ok(list) => list,
            Err(error) => return self.failed(name, &error),
        };
        self.texts(name, &Place::Text, list.comments.iter().map(Vec::as_slice));
        match list.has_more(archive) {
            Ok(false) => {}
            Ok(true) => self.unread(name, Reason::Unlisted),
            Err(error) => self.failed(name, &error),
        }
        let is_workbook = list
            .entries
            .iter()
            .any(|entry| text::is_workbook(&entry.name));
        let before = is_workbook.then(|| {
            let strings = self.strings(name, archive, &list);
            std::mem::replace(&mut self.strings, strings.unwrap_or_default())
        });
        let mut directories = Directories::default();
        for entry in &list.entries {
            self.directories(name, &entry.name, &mut directories);
            if entry.is_directory() {
                continue;
            }
            let inner = name.enter(&entry.name);
            self.name(&inner);
            if entry.is_encrypted {
                self.unread(&inner, Reason::Encrypted);
                continue;
            }
            if self.strings.has_any() && Strings::is_name(&entry.name) {
                continue;
            }
            self.entry(&inner, archive, entry, depth);
            if self.budget.is_spent() {
                self.unread_rest(name);
                break;
            }
        }
        if let Some(before) = before {
            let strings = std::mem::replace(&mut self.strings, before);
            let entry = list
                .entries
                .iter()
                .find(|entry| Strings::is_name(&entry.name));
            if let Some(entry) = entry {
                // Texts that no cell shows are still in the file.
                self.texts(&name.enter(&entry.name), &Place::Text, strings.unused());
                self.report.files += u64::from(strings.has_any());
            }
        }
    }

    /// The texts of a spreadsheet. When they cannot be kept, the file with them is
    /// read as any other.
    fn strings(
        &mut self,
        name: &Name,
        archive: &mut (impl Read + Seek),
        list: &zip::List,
    ) -> Option<Strings> {
        let entry = list
            .entries
            .iter()
            .find(|entry| Strings::is_name(&entry.name))?;
        let packed = entry.open(archive).ok()?;
        let budget = Rc::clone(&self.budget);
        let share = self.share.clone();
        let strings = match open(entry, packed, &budget, &share) {
            Ok(Some(mut content)) => Strings::read(&mut content, &share),
            _ => return None,
        };
        if matches!(&strings, Err(error) if error.kind() == io::ErrorKind::OutOfMemory) {
            self.unread(&name.enter(&entry.name), Reason::TooLarge);
        }
        strings.ok()
    }

    /// Reads one file of an archive.
    fn entry(
        &mut self,
        name: &Name,
        archive: &mut (impl Read + Seek),
        entry: &zip::Entry,
        depth: usize,
    ) {
        let budget = Rc::clone(&self.budget);
        let share = self.share.clone();
        let opened = entry
            .open(archive)
            .and_then(|packed| open(entry, packed, &budget, &share));
        match opened {
            Ok(Some(mut content)) => {
                self.stream(name, Window::new(&mut content as &mut dyn Read), depth + 1);
            }
            Ok(None) => self.unread(
                name,
                Reason::Format("compressed in a way that is not known"),
            ),
            Err(error) => self.failed(name, &error),
        }
    }
}

/// The content of a file in a zip archive, or nothing when it is packed in a way
/// that is not known.
fn open<'open>(
    entry: &zip::Entry,
    packed: impl Read + 'open,
    budget: &'open Budget,
    share: &Share,
) -> io::Result<Option<Checked<Box<dyn Read + 'open>>>> {
    if entry.method == 0 {
        return Ok(Some(Checked::new(Box::new(packed), entry)));
    }
    let unpacked = Unpacked::of_method(entry.method, entry.size, packed, share)?;
    Ok(unpacked
        .map(|inner| Checked::new(Box::new(Metered { inner, budget }) as Box<dyn Read>, entry)))
}

/// The name of the content that a small file of Git LFS stands for.
fn pointer(sample: &[u8]) -> Option<String> {
    const ID: &[u8] = b"\noid sha256:";
    let rest = sample.strip_prefix(POINTER)?;
    let start = memchr::memmem::find(rest, ID)? + ID.len();
    let id = rest.get(start..start + 64)?;
    let is_id = sample.len() < 1024 && id.iter().all(u8::is_ascii_hexdigit);
    is_id.then(|| String::from_utf8_lossy(id).into_owned())
}

/// The name that a file had before gzip packed it.
fn original_name(sample: &[u8]) -> Option<&[u8]> {
    let flags = *sample.get(3)?;
    if !sample.starts_with(b"\x1f\x8b") || flags & 8 == 0 {
        return None;
    }
    let extra = if flags & 4 == 0 {
        0
    } else {
        2 + usize::from(*sample.get(10)?) + (usize::from(*sample.get(11)?) << 8)
    };
    let name = sample.get(10 + extra..)?;
    name.get(..memchr::memchr(0, name)?)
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
