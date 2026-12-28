//! Walks through the paths and reads the files on several threads. What comes
//! out is in the order of the names, whatever thread was first.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use globset::GlobSet;

use crate::fault::guarded;
use crate::finding::Reason;
use crate::history;
use crate::open::{self, Name, Report, STACK, Settings};

/// Files that wait for a thread.
const WAITING: usize = 256;
/// How often the progress is told.
const TICK: Duration = Duration::from_millis(500);

/// Directories without files of anybody. Reading some of them never ends.
const KERNEL: [&str; 3] = ["/dev", "/proc", "/sys"];

pub(crate) struct Plan<'run> {
    pub paths: &'run [PathBuf],
    pub excluded: &'run GlobSet,
    pub settings: Settings,
    pub threads: usize,
    /// Whether the history of repositories is read too.
    pub reads_history: bool,
}

/// What the run tells while it goes on.
pub(crate) enum News {
    Report(Report),
    /// Files done until now, and the bytes that were read or unpacked.
    Progress {
        files: u64,
        bytes: u64,
    },
}

/// What the walk came by and did not read, or left out because of an option.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Passed {
    pub excluded: u64,
    /// Links to a place outside of what is read. Each is named as not read too.
    pub links: u64,
    /// Devices, pipes and sockets.
    pub devices: u64,
    /// Directories that the kernel makes up, such as `/proc`.
    pub kernel: u64,
    /// Repositories whose history was left out because of the option.
    pub histories: u64,
}

struct Job {
    number: u64,
    path: PathBuf,
    is_repository: bool,
}

/// What all threads share.
#[derive(Clone, Copy)]
struct Crew<'run> {
    settings: Settings,
    threads: usize,
    is_stopped: &'run AtomicBool,
    repositories: &'run Mutex<()>,
    roots: &'run [PathBuf],
}

/// Reads everything, and stops when `tell` fails.
pub(crate) fn run<E>(
    plan: &Plan<'_>,
    mut tell: impl FnMut(News) -> Result<(), E>,
) -> Result<Passed, E> {
    let (jobs, waiting) = mpsc::sync_channel::<Job>(WAITING);
    let waiting = Mutex::new(waiting);
    let (results, reports) = mpsc::channel();
    let is_stopped = &AtomicBool::new(false);
    let repositories = Mutex::new(());
    let roots: Vec<PathBuf> = plan
        .paths
        .iter()
        .filter_map(|path| path.canonicalize().ok())
        .collect();
    let roots = &roots[..];
    let crew = Crew {
        settings: plan.settings,
        threads: plan.threads,
        is_stopped,
        repositories: &repositories,
        roots,
    };
    thread::scope(|scope| {
        for _ in 0..plan.threads.max(1) {
            let (results, waiting) = (results.clone(), &waiting);
            let worker = move || work(waiting, &results, crew);
            let started = thread::Builder::new()
                .stack_size(STACK)
                .spawn_scoped(scope, worker);
            started.expect("the system gives a thread");
        }
        let walker = scope.spawn(move || {
            let mut walk = Walk {
                plan,
                roots,
                jobs,
                results,
                number: 0,
                is_stopped,
                passed: Passed::default(),
            };
            for path in plan.paths {
                if walk.argument(path).is_err() {
                    break;
                }
            }
            walk.passed
        });
        let told = collect(&reports, &mut tell);
        // Without a reader the threads and the walk stop at the next file.
        is_stopped.store(told.is_err(), Ordering::Relaxed);
        drop(reports);
        let passed = walker.join().expect("the walk does not fail");
        told.map(|()| passed)
    })
}

/// Passes the reports on in their order.
fn collect<E>(
    reports: &Receiver<(u64, Report)>,
    tell: &mut impl FnMut(News) -> Result<(), E>,
) -> Result<(), E> {
    let mut early = BTreeMap::new();
    let (mut next, mut files) = (0, 0);
    loop {
        match reports.recv_timeout(TICK) {
            Ok((number, report)) => {
                files += report.files;
                early.insert(number, report);
                while let Some(report) = early.remove(&next) {
                    tell(News::Report(report))?;
                    next += 1;
                }
            }
            Err(RecvTimeoutError::Timeout) => tell(News::Progress {
                files,
                bytes: open::DONE.load(Ordering::Relaxed),
            })?,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}

fn work(waiting: &Mutex<Receiver<Job>>, results: &Sender<(u64, Report)>, plan: Crew<'_>) {
    let Crew {
        settings,
        threads,
        is_stopped,
        repositories,
        roots,
    } = plan;
    loop {
        let job = waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .recv();
        let Ok(job) = job else {
            return;
        };
        if is_stopped.load(Ordering::Relaxed) {
            continue;
        }
        let report = guarded(|| {
            if job.is_repository {
                // It takes all threads itself, so one at a time.
                let _alone = repositories.lock().unwrap_or_else(PoisonError::into_inner);
                history::read(&job.path, settings, threads)
            } else {
                let mut report = open::read_file(&job.path, settings);
                let is_here = |target: PathBuf| is_inside(&target, roots);
                report.resolve(|id| history::pointed(&job.path, id).is_some_and(is_here));
                report
            }
        });
        let report = report.unwrap_or_else(|| Report {
            unread: vec![(Name::new(job.path.as_path()), Reason::Fault)],
            ..Report::default()
        });
        // Nobody listens any more, and what waits is taken away until the walk ends.
        _ = results.send((job.number, report));
    }
}

/// Whether a place is read by its own name.
fn is_inside(path: &Path, roots: &[PathBuf]) -> bool {
    path.canonicalize()
        .is_ok_and(|target| roots.iter().any(|root| target.starts_with(root)))
}

fn unread(name: Name, error: &io::Error) -> Report {
    Report {
        unread: vec![(name, Reason::Failed(error.to_string()))],
        ..Report::default()
    }
}

struct Walk<'run> {
    plan: &'run Plan<'run>,
    roots: &'run [PathBuf],
    jobs: SyncSender<Job>,
    results: Sender<(u64, Report)>,
    number: u64,
    is_stopped: &'run AtomicBool,
    passed: Passed,
}

/// Nobody listens any more.
struct Stopped;

impl Walk<'_> {
    /// Reads what an argument names. A link is followed here, because somebody
    /// asked for it.
    fn argument(&mut self, path: &Path) -> Result<(), Stopped> {
        match fs::metadata(path) {
            Err(error) => self.tell(unread(Name::new(path), &error)),
            Ok(found) if found.is_dir() => self.directory(path),
            Ok(found) if found.is_file() => self.file(path.to_owned()),
            Ok(_) => self.tell(Report {
                unread: vec![(
                    Name::new(path),
                    Reason::Format("a device, a pipe or a socket"),
                )],
                ..Report::default()
            }),
        }
    }

    /// Names something whose content is in another place that is not read.
    fn elsewhere(&mut self, path: &Path, what: &'static str) -> Result<(), Stopped> {
        self.passed.links += 1;
        self.tell(Report {
            unread: vec![(Name::new(path), Reason::Elsewhere(what))],
            ..Report::default()
        })
    }

    fn tell(&mut self, report: Report) -> Result<(), Stopped> {
        self.number += 1;
        self.results
            .send((self.number - 1, report))
            .map_err(|_| Stopped)
    }

    fn file(&mut self, path: PathBuf) -> Result<(), Stopped> {
        self.job(path, false)
    }

    fn job(&mut self, path: PathBuf, is_repository: bool) -> Result<(), Stopped> {
        self.number += 1;
        let number = self.number - 1;
        self.jobs
            .send(Job {
                number,
                path,
                is_repository,
            })
            .map_err(|_| Stopped)
    }

    /// Goes through a directory without going deeper on the stack.
    fn directory(&mut self, root: &Path) -> Result<(), Stopped> {
        let mut waiting = vec![root.to_owned()];
        while let Some(path) = waiting.pop() {
            if self.is_stopped.load(Ordering::Relaxed) {
                return Err(Stopped);
            }
            if path != root {
                if cfg!(unix) && KERNEL.iter().any(|kernel| path == Path::new(kernel)) {
                    self.passed.kernel += 1;
                    continue;
                }
                let found = match fs::symlink_metadata(&path) {
                    Ok(found) => found.file_type(),
                    Err(error) => {
                        self.tell(unread(Name::new(path), &error))?;
                        continue;
                    }
                };
                if found.is_symlink() {
                    if self.leads_out(&path) {
                        self.elsewhere(&path, "a link to somewhere else, which is not followed")?;
                    }
                    self.name(&path)?;
                    continue;
                }
                if found.is_file() {
                    // The repository of a submodule or a second working tree.
                    if path.file_name().is_some_and(|name| name == ".git") {
                        let target = history::pointer(&path);
                        if target.is_some_and(|target| self.leads_out(&target)) {
                            self.elsewhere(
                                &path,
                                "the repository of this directory is somewhere else",
                            )?;
                        }
                    }
                    self.file(path)?;
                    continue;
                }
                if !found.is_dir() {
                    self.passed.devices += 1;
                    continue;
                }
            }
            self.name(&path)?;
            let is_repository = history::is_repository(&path);
            if is_repository {
                if self.plan.reads_history {
                    self.job(path.clone(), true)?;
                } else {
                    self.passed.histories += 1;
                }
            }
            let is_git = is_repository || history::is_working_tree(&path);
            match entries(&path) {
                Ok(entries) => {
                    for entry in entries.into_iter().rev() {
                        let inside = entry.strip_prefix(root).unwrap_or(&entry);
                        let name = entry.strip_prefix(&path).unwrap_or(&entry);
                        if is_git && history::is_covered(name) {
                            continue;
                        }
                        if self.plan.excluded.is_match(inside)
                            || self.plan.excluded.is_match(&entry)
                        {
                            self.passed.excluded += 1;
                        } else {
                            waiting.push(entry);
                        }
                    }
                }
                Err(error) => self.tell(unread(Name::new(path), &error))?,
            }
        }
        Ok(())
    }

    /// Whether a link leads to a file or directory that is not read by its own name.
    fn leads_out(&self, path: &Path) -> bool {
        let is_content = |found: fs::Metadata| found.is_file() || found.is_dir();
        fs::metadata(path).is_ok_and(is_content) && !is_inside(path, self.roots)
    }

    /// Looks at the name of something that is not a file with content.
    fn name(&mut self, path: &Path) -> Result<(), Stopped> {
        let report = open::read_name(&Name::new(path), self.plan.settings);
        if report.findings.is_empty() && report.examples == 0 {
            return Ok(());
        }
        self.tell(report)
    }
}

/// What is in a directory, by name.
fn entries(path: &Path) -> io::Result<Vec<PathBuf>> {
    let mut entries = fs::read_dir(path)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<PathBuf>>>()?;
    entries.sort();
    Ok(entries)
}
