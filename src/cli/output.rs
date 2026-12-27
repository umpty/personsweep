//! The one place that everything is written through.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

/// The standard output, or a file that appears when it is complete.
pub(super) struct Output {
    writer: Option<BufWriter<Box<dyn Write>>>,
    /// The file while it is written, and the name it gets.
    pending: Option<(PathBuf, PathBuf)>,
}

impl Output {
    pub(super) fn stdout() -> Self {
        Self {
            writer: Some(BufWriter::new(Box::new(io::stdout().lock()))),
            pending: None,
        }
    }

    /// Writes next to the file first. The result says where the personal data is,
    /// so nobody else can read it.
    pub(super) fn file(path: &Path) -> io::Result<Self> {
        if fs::metadata(path).is_ok_and(|found| !found.is_file()) {
            let device = OpenOptions::new().write(true).open(path)?;
            return Ok(Self::to(device, None));
        }
        let target = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        let name = target
            .file_name()
            .ok_or(io::ErrorKind::InvalidInput)?
            .to_string_lossy()
            .into_owned();
        let temporary =
            target.with_file_name(format!(".{name}.personsweep-{}", std::process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&temporary)?;
        Ok(Self::to(file, Some((temporary, target))))
    }

    fn to(file: File, pending: Option<(PathBuf, PathBuf)>) -> Self {
        Self {
            writer: Some(BufWriter::new(Box::new(file))),
            pending,
        }
    }

    pub(super) fn finish(mut self) -> io::Result<()> {
        if let Some(mut writer) = self.writer.take() {
            writer.flush()?;
        }
        if let Some((temporary, target)) = &self.pending {
            fs::rename(temporary, target)?;
        }
        self.pending = None;
        Ok(())
    }
}

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match &mut self.writer {
            Some(writer) => writer.write(bytes),
            None => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.as_mut().map_or(Ok(()), Write::flush)
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.writer = None;
        if let Some((temporary, _)) = &self.pending {
            let _ = fs::remove_file(temporary);
        }
    }
}
