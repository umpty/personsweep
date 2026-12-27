//! The one place that everything is written through.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

/// The standard output, or a file that appears when the result is complete.
pub(super) enum Output {
    Stream(BufWriter<Box<dyn Write>>),
    /// The result stays in memory until its end, so that a run that is stopped
    /// leaves nothing behind.
    File {
        path: PathBuf,
        content: Vec<u8>,
    },
}

impl Output {
    pub(super) fn stdout() -> Self {
        Self::Stream(BufWriter::new(Box::new(io::stdout().lock())))
    }

    /// Fails at once when the file cannot be written, and not after a long run.
    pub(super) fn file(path: &Path) -> io::Result<Self> {
        if fs::metadata(path).is_ok_and(|found| !found.is_file()) {
            let device = OpenOptions::new().write(true).open(path)?;
            return Ok(Self::Stream(BufWriter::new(Box::new(device))));
        }
        let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        fs::remove_file(create_next_to(&path)?.0)?;
        Ok(Self::File {
            path,
            content: Vec::new(),
        })
    }

    pub(super) fn finish(self) -> io::Result<()> {
        match self {
            Self::Stream(mut stream) => stream.flush(),
            Self::File { path, content } => {
                let (temporary, mut file) = create_next_to(&path)?;
                let written = file
                    .write_all(&content)
                    .and_then(|()| file.sync_all())
                    .and_then(|()| fs::rename(&temporary, &path));
                if written.is_err() {
                    let _ = fs::remove_file(&temporary);
                }
                written
            }
        }
    }
}

/// Makes an empty file in the same directory. The result says where the personal
/// data is, so nobody else can read it.
fn create_next_to(path: &Path) -> io::Result<(PathBuf, File)> {
    let name = path
        .file_name()
        .ok_or(io::ErrorKind::InvalidInput)?
        .to_string_lossy();
    let temporary = path.with_file_name(format!(".{name}.personsweep-{}", std::process::id()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(&temporary)?;
    Ok((temporary, file))
}

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Stream(stream) => stream.write(bytes),
            Self::File { content, .. } => content.write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Stream(stream) => stream.flush(),
            Self::File { .. } => Ok(()),
        }
    }
}
