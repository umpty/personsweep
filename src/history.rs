//! Reads every version of every file that a Git repository still has, without
//! running Git or anything that the settings of the repository name.

use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use gix_hash::ObjectId;
use gix_object::{CommitRef, Find, Kind as Object, TagRef, TreeRefIter};
use gix_odb::HandleArc;
use gix_odb::HeaderExt;
use gix_odb::store::init::Options;

use crate::detect::{self, Context};
use crate::finding::{Finding, Place, Position, Reason, Slot, Tally};
use crate::open::{self, Commit, Name, Report, STACK, Settings};

/// The largest version of a file that is read. All of it has to be in memory.
const LARGEST: u64 = 1 << 30;
/// Memory for one object that the repository says it needs.
const LARGEST_ALLOCATION: usize = 2 << 30;
/// Versions that wait for a thread.
const WAITING: usize = 512;
const DEEPEST: usize = 512;

/// Whether a directory is that of a repository, such as `.git`.
pub(crate) fn is_repository(path: &Path) -> bool {
    path.join("HEAD").is_file() && path.join("objects").is_dir() && path.join("refs").is_dir()
}

/// Whether a directory is that of a second working tree, which has no objects of
/// its own.
pub(crate) fn is_working_tree(path: &Path) -> bool {
    path.join("HEAD").is_file() && path.join("commondir").is_file()
}

/// Whether what is in the directory of a repository is read as objects, or only
/// repeats names of files and authors.
pub(crate) fn is_covered(name: &Path) -> bool {
    let name = name.to_string_lossy();
    matches!(&*name, "objects" | "logs" | "index" | "reftable") || name.starts_with("sharedindex.")
}

/// How many packs are there without an index that has all of their objects. The
/// library leaves these out without a word.
fn unlisted_packs(repository: &Path, hash: gix_hash::Kind) -> u64 {
    let Ok(entries) = fs::read_dir(repository.join("objects/pack")) else {
        return 0;
    };
    let packs = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|end| end == "pack"));
    packs
        .filter(|pack| !is_listed(pack, hash).unwrap_or(false))
        .count() as u64
}

/// Whether the index of a pack is whole and has as many objects as the pack.
fn is_listed(pack: &Path, hash: gix_hash::Kind) -> io::Result<bool> {
    let mut header = [0; 12];
    File::open(pack)?.read_exact(&mut header)?;
    let index = File::open(pack.with_extension("idx"))?;
    let size = index.metadata()?.len();
    let sum = hash.len_in_bytes() as u64;
    let mut index = BufReader::with_capacity(1 << 20, index);
    let Some(length) = size.checked_sub(sum) else {
        return Ok(false);
    };
    let mut start = [0; 8 + 256 * 4];
    index.read_exact(&mut start)?;
    let mut hasher = gix_hash::hasher(hash);
    hasher.update(&start);
    let mut rest = index
        .by_ref()
        .take(length.saturating_sub(start.len() as u64));
    loop {
        let block = rest.fill_buf()?;
        if block.is_empty() {
            break;
        }
        hasher.update(block);
        let count = block.len();
        rest.consume(count);
    }
    let mut expected = Vec::new();
    index.read_to_end(&mut expected)?;
    let is_whole = hasher
        .try_finalize()
        .is_ok_and(|found| found.as_slice() == expected);
    // The second version starts with a mark and its number. Then both have 256
    // counts, of which the last one is that of all objects.
    let counts = if start.starts_with(b"\xfftOc") {
        &start[8..]
    } else {
        &start[..256 * 4]
    };
    Ok(is_whole && header.starts_with(b"PACK") && counts.ends_with(&header[8..]))
}

thread_local! {
    static IS_GUARDED: Cell<bool> = const { Cell::new(false) };
}

/// Whether a panic on this thread is one that is caught here and told as damage.
pub(crate) fn is_guarded() -> bool {
    IS_GUARDED.get()
}

/// Reads a damaged repository without an end of the program: the library that
/// reads it can stop on what no repository should have.
fn guarded<T>(read: impl FnOnce() -> T) -> Option<T> {
    IS_GUARDED.set(true);
    let result = catch_unwind(AssertUnwindSafe(read));
    IS_GUARDED.set(false);
    result.ok()
}

struct Version {
    /// Counted from the oldest.
    number: u64,
    id: ObjectId,
    name: Name,
}

type Found = BTreeMap<(Option<Arc<[u8]>>, Vec<Arc<[u8]>>), Versions>;

/// What is in all versions of one file together.
struct Versions {
    name: Name,
    first: u64,
    /// Each with the number of the version it was first in.
    findings: Vec<(u64, Finding)>,
    unread: BTreeMap<Reason, (u64, Name)>,
}

/// Reads all versions of all files, and the messages of commits and tags.
pub(crate) fn read(repository: &Path, settings: Settings, threads: usize) -> Report {
    let is_inside = repository.file_name().is_some_and(|name| name == ".git");
    let file = match repository.parent().filter(|_| is_inside) {
        Some(parent) if parent.as_os_str().is_empty() => Path::new("."),
        Some(parent) => parent,
        None => repository,
    };
    let file: Arc<Path> = Arc::from(file);
    let mut report = Report::default();
    let result = guarded(|| read_all(repository, &file, settings, threads, &mut report));
    let reason = match result {
        Some(Ok(())) => return report,
        Some(Err(reason)) => reason,
        None => Reason::Damaged,
    };
    report.unread.push((Name::new(repository), reason));
    report
}

/// The objects of a repository in the order they were packed, by their kind.
#[derive(Default)]
struct Objects {
    commits: Vec<(i64, ObjectId, ObjectId)>,
    contents: Vec<ObjectId>,
    missing: u64,
}

fn read_all(
    repository: &Path,
    file: &Arc<Path>,
    settings: Settings,
    threads: usize,
    report: &mut Report,
) -> Result<(), Reason> {
    let options = Options {
        alloc_limit_bytes: Some(LARGEST_ALLOCATION),
        ..Options::default()
    };
    let store = gix_odb::at_opts(repository.join("objects"), hash(repository), None, options)
        .and_then(|store: gix_odb::Handle| store.into_arc())
        .map_err(|error| Reason::Failed(error.to_string()))?;
    let mut all = objects(&store, file, settings, report)?;
    all.missing += unlisted_packs(repository, hash(repository));
    all.commits.sort_unstable();
    let (versions, waiting) = mpsc::sync_channel::<Version>(WAITING);
    let waiting = Mutex::new(waiting);
    let (results, reports) = mpsc::channel();
    let found = thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            let (store, waiting, results) = (store.clone(), &waiting, results.clone());
            let worker = move || work(store, waiting, &results, settings);
            let started = thread::Builder::new()
                .stack_size(STACK)
                .spawn_scoped(scope, worker);
            started.expect("the system gives a thread");
        }
        drop(results);
        let collector = scope.spawn(move || collect(&reports));
        let mut walk = Walk {
            store: &store,
            file,
            seen: HashSet::new(),
            versions: &versions,
            missing: 0,
            number: 0,
        };
        for (_, commit, tree) in &all.commits {
            let id: Arc<str> = Arc::from(commit.to_string());
            walk.tree(tree, &id, &mut Vec::new(), 0);
        }
        // What was added and never committed, or lost its commit.
        for id in &all.contents {
            if walk.seen.insert(*id) {
                let commit = Commit {
                    path: None,
                    id: Arc::from(id.to_string()),
                    is_known: false,
                };
                walk.send(*id, commit);
            }
        }
        all.missing += walk.missing;
        drop(versions);
        collector.join().map_err(|_| Reason::Damaged)
    })?;
    let mut files: Vec<Versions> = found.0.into_values().collect();
    files.sort_by_key(|versions| versions.first);
    for versions in files {
        report.unread.extend(
            versions
                .unread
                .into_iter()
                .map(|(reason, (_, name))| (name, reason)),
        );
        if !versions.findings.is_empty() {
            let findings = versions.findings.into_iter().map(|(_, finding)| finding);
            report.findings.push((versions.name, findings.collect()));
        }
    }
    report.add_counts(&found.1);
    report.histories += 1;
    if all.missing > 0 {
        report
            .unread
            .push((Name::new(repository), Reason::Missing(all.missing)));
    }
    if repository.join("shallow").is_file() {
        report.shallow += 1;
    }
    Ok(())
}

/// The kind of hash that the objects are named by.
fn hash(repository: &Path) -> gix_hash::Kind {
    let settings = fs::read(repository.join("config")).unwrap_or_default();
    let is_new = String::from_utf8_lossy(&settings).lines().any(|line| {
        line.split_once('=').is_some_and(|(key, value)| {
            key.trim().eq_ignore_ascii_case("objectformat")
                && value.trim().eq_ignore_ascii_case("sha256")
        })
    });
    if is_new {
        gix_hash::Kind::Sha256
    } else {
        gix_hash::Kind::Sha1
    }
}

/// Lists all objects, and reads the messages of commits and tags.
fn objects(
    store: &HandleArc,
    file: &Arc<Path>,
    settings: Settings,
    report: &mut Report,
) -> Result<Objects, Reason> {
    let mut objects = Objects::default();
    let mut buffer = Vec::new();
    let order = gix_odb::store::iter::Ordering::PackAscendingOffsetThenLooseLexicographical;
    let ids = store
        .iter()
        .map_err(|_| Reason::Damaged)?
        .with_ordering(order);
    let mut seen = HashSet::new();
    for id in ids {
        let Ok(id) = id else {
            objects.missing += 1;
            continue;
        };
        let Ok(header) = store.header(id) else {
            objects.missing += 1;
            continue;
        };
        match header.kind() {
            Object::Tree => {}
            Object::Blob => objects.contents.push(id),
            _ if !seen.insert(id) => {}
            kind => {
                let Ok(Some(data)) = store.try_find(&id, &mut buffer) else {
                    objects.missing += 1;
                    continue;
                };
                let text = if kind == Object::Commit {
                    let Ok(commit) = CommitRef::from_bytes(data.data, id.kind()) else {
                        objects.missing += 1;
                        continue;
                    };
                    let time = commit.time().map_or(0, |time| time.seconds);
                    objects.commits.push((time, id, commit.tree()));
                    commit.message.to_vec()
                } else {
                    match TagRef::from_bytes(data.data, id.kind()) {
                        Ok(tag) => tag.message.to_vec(),
                        Err(_) => continue,
                    }
                };
                message(&text, &id, file, settings, report);
            }
        }
    }
    Ok(objects)
}

/// Looks at the message of a commit or a tag. Its authors sign it with their
/// addresses, so these are never sure.
fn message(text: &[u8], id: &ObjectId, file: &Arc<Path>, settings: Settings, report: &mut Report) {
    let (mut tally, slot) = (Tally::default(), Slot::default());
    let context = Context {
        names_authors: true,
        ..Context::TEXT
    };
    for (row, line) in text.split(|byte| *byte == b'\n').enumerate() {
        let position = Position {
            line: row as u64 + 1,
            row: row as u64,
            character: 0,
        };
        detect::scan(
            line,
            settings.kinds,
            context,
            &mut tally.at(&Place::Message, &slot, position),
        );
    }
    report.examples += tally.examples();
    let findings = tally.findings();
    if !findings.is_empty() {
        let mut name = Name::new(Arc::clone(file));
        name.commit = Some(Commit {
            path: None,
            id: Arc::from(id.to_string()),
            is_known: true,
        });
        report.findings.push((name, findings));
    }
}

/// Goes through the trees of the commits, the oldest first, and passes on each
/// content the first time that it is there.
struct Walk<'walk> {
    store: &'walk HandleArc,
    file: &'walk Arc<Path>,
    seen: HashSet<ObjectId>,
    versions: &'walk mpsc::SyncSender<Version>,
    missing: u64,
    number: u64,
}

impl Walk<'_> {
    fn tree(&mut self, id: &ObjectId, commit: &Arc<str>, path: &mut Vec<u8>, depth: usize) {
        if !self.seen.insert(*id) {
            return;
        }
        let mut buffer = Vec::new();
        let data = match self.store.try_find(id, &mut buffer) {
            Ok(Some(data)) if data.kind == Object::Tree && depth < DEEPEST => data.data,
            _ if *id == ObjectId::empty_tree(id.kind()) => return,
            _ => {
                self.missing += 1;
                return;
            }
        };
        for entry in TreeRefIter::from_bytes(data, id.kind()) {
            let Ok(entry) = entry else {
                self.missing += 1;
                return;
            };
            if entry.mode.is_commit() {
                // A submodule has a repository of its own.
                continue;
            }
            let length = path.len();
            if length > 0 {
                path.push(b'/');
            }
            path.extend_from_slice(entry.filename);
            let id = entry.oid.to_owned();
            if entry.mode.is_tree() {
                self.tree(&id, commit, path, depth + 1);
            } else if self.seen.insert(id) {
                let commit = Commit {
                    path: Some(Arc::from(&path[..])),
                    id: Arc::clone(commit),
                    is_known: true,
                };
                self.send(id, commit);
            }
            path.truncate(length);
        }
    }

    fn send(&mut self, id: ObjectId, commit: Commit) {
        let mut name = Name::new(Arc::clone(self.file));
        name.commit = Some(commit);
        let number = self.number;
        self.number += 1;
        // The threads end only when nothing is sent any more.
        _ = self.versions.send(Version { number, id, name });
    }
}

fn work(
    store: HandleArc,
    waiting: &Mutex<Receiver<Version>>,
    results: &Sender<(u64, Report)>,
    settings: Settings,
) {
    let mut store = store;
    store.set_pack_cache(|| Box::new(gix_pack::cache::lru::StaticLinkedList::<64>::default()));
    let mut buffer = Vec::new();
    loop {
        let version = waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .recv();
        let Ok(Version { number, id, name }) = version else {
            return;
        };
        let read = guarded(|| content(&store, &id, &name, &mut buffer, settings));
        let report = read.unwrap_or_else(|| failed(&name, Reason::Damaged));
        _ = results.send((number, report));
    }
}

fn failed(name: &Name, reason: Reason) -> Report {
    Report {
        unread: vec![(name.clone(), reason)],
        ..Report::default()
    }
}

fn content(
    store: &HandleArc,
    id: &ObjectId,
    name: &Name,
    buffer: &mut Vec<u8>,
    settings: Settings,
) -> Report {
    match store.header(id) {
        Ok(header) if header.size() > LARGEST => return failed(name, Reason::TooLarge),
        Ok(_) => {}
        Err(_) => return failed(name, Reason::Missing(1)),
    }
    match store.try_find(id, buffer) {
        Ok(Some(data)) => {
            let size = data.data.len() as u64;
            open::read_stream(name, &mut io::Cursor::new(data.data), size, settings)
        }
        _ => failed(name, Reason::Damaged),
    }
}

/// Puts the versions of each file together.
fn collect(reports: &Receiver<(u64, Report)>) -> (Found, Report) {
    let mut found = Found::new();
    let mut counts = Report::default();
    for (number, report) in reports {
        counts.add_counts(&report);
        for (name, findings) in report.findings {
            entry(&mut found, number, name).add(number, findings);
        }
        for (name, reason) in report.unread {
            let known = entry(&mut found, number, name.clone());
            let first = known
                .unread
                .entry(reason)
                .or_insert_with(|| (number, name.clone()));
            if number < first.0 {
                *first = (number, name);
            }
        }
    }
    (found, counts)
}

fn entry(found: &mut Found, number: u64, name: Name) -> &mut Versions {
    let commit = name.commit.as_ref();
    // Contents without a commit have nothing in common.
    let path = commit.map(|commit| {
        commit
            .path
            .clone()
            .unwrap_or_else(|| Arc::from(commit.id.as_bytes()))
    });
    let versions = found
        .entry((path, name.inside.clone()))
        .or_insert_with(|| Versions {
            name: name.clone(),
            first: number,
            findings: Vec::new(),
            unread: BTreeMap::new(),
        });
    if number < versions.first {
        (versions.first, versions.name) = (number, name);
    }
    versions
}

impl Versions {
    /// Keeps the lines of the first version and the number of values in the one
    /// that has the most, because the same ones are in most versions of a file.
    fn add(&mut self, number: u64, findings: Vec<Finding>) {
        for finding in findings {
            let same = |known: &&mut (u64, Finding)| {
                let known = &known.1;
                known.place == finding.place
                    && known.kind == finding.kind
                    && known.certainty == finding.certainty
            };
            let Some((first, known)) = self.findings.iter_mut().find(same) else {
                self.findings.push((number, finding));
                continue;
            };
            let versions = known.versions + 1;
            let values = known.values.max(finding.values);
            let rows = known.rows.max(finding.rows);
            if number < *first {
                (*first, *known) = (number, finding);
            }
            (known.versions, known.values, known.rows) = (versions, values, rows);
        }
        self.findings.sort_by(|one, other| {
            (&one.1.place, one.1.certainty, one.1.kind).cmp(&(
                &other.1.place,
                other.1.certainty,
                other.1.kind,
            ))
        });
    }
}

/// Where a `.git` file says that the repository is, when it is one of those.
pub(crate) fn pointer(path: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(path)
        .ok()
        .filter(|text| text.len() < 8192)?;
    let target = text.strip_prefix("gitdir:")?.trim();
    Some(path.parent()?.join(target))
}
