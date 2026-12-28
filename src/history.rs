//! Reads every version of every file that a Git repository still has, without
//! running Git or anything that the settings of the repository name.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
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
use crate::fault::guarded;
use crate::finding::{Finding, Place, Position, Reason, Slot, Tally};
use crate::memory::Share;
use crate::open::{self, Commit, Name, Report, STACK, Settings};

/// Memory for one object that the repository says it needs.
const LARGEST_ALLOCATION: usize = 512 << 20;
/// Memory for the objects that others are made of, for all threads together.
const CACHE: usize = 96 << 20;
/// A buffer that is larger is not kept for the next object.
const LARGEST_KEPT: usize = 8 << 20;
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

/// What is in the directory with objects and is none of the files that Git reads
/// there, such as a pack that was never finished.
fn leftovers(repository: &Path) -> Vec<PathBuf> {
    let objects = repository.join("objects");
    let mut found = Vec::new();
    let mut waiting = vec![objects.clone()];
    while let Some(directory) = waiting.pop() {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => waiting.push(path),
                Ok(kind) if kind.is_file() => {
                    let inside = path.strip_prefix(&objects).unwrap_or(&path);
                    if !is_of_git(&inside.to_string_lossy().replace('\\', "/")) {
                        found.push(path);
                    }
                }
                _ => {}
            }
        }
    }
    found.sort();
    found
}

/// Whether Git itself reads a file with this name among the objects.
fn is_of_git(name: &str) -> bool {
    let is_hash =
        |part: &str| part.len() >= 38 && part.bytes().all(|byte| byte.is_ascii_hexdigit());
    let Some((directory, file)) = name.split_once('/') else {
        return false;
    };
    let (stem, end) = file.rsplit_once('.').unwrap_or((file, ""));
    match directory {
        "info" => {
            matches!(
                file,
                "packs" | "alternates" | "http-alternates" | "commit-graph"
            ) || file.starts_with("commit-graphs/")
        }
        "pack" => {
            let is_pack = stem.strip_prefix("pack-").is_some_and(is_hash);
            let ends = ["pack", "idx", "rev", "mtimes", "bitmap", "keep", "promisor"];
            is_pack && ends.contains(&end) || file.starts_with("multi-pack-index")
        }
        _ => directory.len() == 2 && u8::from_str_radix(directory, 16).is_ok() && is_hash(file),
    }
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
    for path in leftovers(repository) {
        report.add(open::read_file(&path, settings));
    }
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
            let cache = CACHE / threads.max(1);
            let worker = move || work(store, repository, waiting, &results, (settings, cache));
            let started = thread::Builder::new()
                .stack_size(STACK)
                .spawn_scoped(scope, worker);
            started.expect("the system gives a thread");
        }
        let collector = scope.spawn(move || collect(&reports));
        let mut walk = Walk {
            store: &store,
            file,
            seen: HashSet::new(),
            versions: &versions,
            missing: 0,
            number: 0,
            results,
            settings,
            names: HashSet::new(),
            repository,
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
        drop(walk);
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
    results: Sender<(u64, Report)>,
    settings: Settings,
    /// The paths whose name was looked at.
    names: HashSet<Vec<u8>>,
    repository: &'walk Path,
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
            let length = path.len();
            if length > 0 {
                path.push(b'/');
            }
            path.extend_from_slice(entry.filename);
            if !self.names.contains(path.as_slice()) {
                self.names.insert(path.clone());
                self.name(path, commit, entry.mode.is_commit());
            }
            if entry.mode.is_commit() {
                // A submodule has a repository of its own.
                path.truncate(length);
                continue;
            }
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

    /// Looks at a name that is new, whatever its content is.
    fn name(&mut self, path: &[u8], commit: &Arc<str>, is_submodule: bool) {
        let mut name = Name::new(Arc::clone(self.file));
        name.commit = Some(Commit {
            path: Some(Arc::from(path)),
            id: Arc::clone(commit),
            is_known: true,
        });
        let mut report = open::read_name(&name, self.settings);
        if is_submodule && !self.has_submodule(path) {
            let reason = Reason::Elsewhere(
                "a submodule that is not here. git submodule update --init gets it",
            );
            report.unread.push((name, reason));
        }
        if !report.findings.is_empty() || !report.unread.is_empty() || report.examples > 0 {
            _ = self.results.send((self.number, report));
            self.number += 1;
        }
    }

    /// Whether the repository of a submodule is in the working tree or next to the
    /// objects of this one.
    fn has_submodule(&self, path: &[u8]) -> bool {
        let path = String::from_utf8_lossy(path);
        self.file.join(&*path).join(".git").exists()
            || self
                .repository
                .join("modules")
                .join(&*path)
                .join("HEAD")
                .exists()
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
    repository: &Path,
    waiting: &Mutex<Receiver<Version>>,
    results: &Sender<(u64, Report)>,
    (settings, cache): (Settings, usize),
) {
    let mut store = store;
    store
        .set_pack_cache(move || Box::new(gix_pack::cache::lru::StaticLinkedList::<64>::new(cache)));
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
        let mut report = read.unwrap_or_else(|| failed(&name, Reason::Damaged));
        report.resolve(|id| stored(repository, id).exists());
        if buffer.capacity() > LARGEST_KEPT {
            buffer = Vec::new();
        }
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
    let share = Share::default();
    let Ok(header) = store.header(id) else {
        return failed(name, Reason::Missing(1));
    };
    // Twice, for the object and the one that it is made of.
    let Ok(_lease) = share.take(header.size().saturating_mul(2)) else {
        return failed(name, Reason::TooLarge);
    };
    match store.try_find(id, buffer) {
        Ok(Some(data)) => {
            let size = data.data.len() as u64;
            open::read_stream(
                name,
                &mut io::Cursor::new(data.data),
                size,
                settings,
                share.clone(),
            )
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

/// Where Git LFS keeps large content in a repository.
fn stored(repository: &Path, id: &str) -> PathBuf {
    repository
        .join("lfs/objects")
        .join(&id[..2])
        .join(&id[2..4])
        .join(id)
}

/// Where the content of a file is that only points to it, in the repository that
/// the file belongs to.
pub(crate) fn pointed(file: &Path, id: &str) -> Option<PathBuf> {
    let file = file.canonicalize().ok()?;
    let repository = file.ancestors().skip(1).find_map(|directory| {
        let git = directory.join(".git");
        if git.is_dir() {
            Some(git)
        } else {
            pointer(&git)
        }
    })?;
    Some(stored(&repository, id)).filter(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_files_that_git_reads() {
        let hash = "a".repeat(40);
        for name in [
            format!("aa/{}", &hash[2..]),
            format!("pack/pack-{hash}.pack"),
            format!("pack/pack-{hash}.idx"),
            "info/commit-graphs/commit-graph-chain".to_owned(),
            "pack/multi-pack-index".to_owned(),
        ] {
            assert!(is_of_git(&name), "{name}");
        }
        for name in [
            "pack/tmp_pack_x1B2",
            "aa/tmp_obj_x",
            "notes.txt",
            "pack/pack-x.pack",
            "zz/aa",
            "info/bsn.csv",
        ] {
            assert!(!is_of_git(name), "{name}");
        }
    }
}
