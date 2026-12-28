//! zombie.core.logger.LimitSizeFileOutputStream: the stream MainScreenState.main puts behind console.txt.
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// zombie.core.logger.LimitSizeFileOutputStream: a file that starts over (truncated) when a write would take it past
/// `max_kilobytes`; that write then goes whole into the new file, however long it is.
pub struct LimitSizeFileOutputStream {
    path: PathBuf,
    max_kilobytes: i32,
    bytes_written: i64,
    out: File,
}

impl LimitSizeFileOutputStream {
    /// zombie.core.logger.LimitSizeFileOutputStream.LimitSizeFileOutputStream(File, int): the file truncated.
    pub fn new(path: &Path, max_kilobytes: i32) -> io::Result<Self> {
        Ok(Self {
            path: path.to_path_buf(),
            max_kilobytes,
            bytes_written: 0,
            out: File::create(path)?,
        })
    }
}

impl Write for LimitSizeFileOutputStream {
    /// zombie.core.logger.LimitSizeFileOutputStream.write and ensureCapacity: the whole buffer in one call.
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut total = self.bytes_written + buf.len() as i64;
        if total > i64::from(self.max_kilobytes) * 1024 {
            self.out = File::create(&self.path)?;
            total = buf.len() as i64;
        }
        self.bytes_written = total;
        self.out.write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}
