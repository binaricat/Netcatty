//! One staged replacement for settings and dialog-selected files. The sibling
//! temporary file is removed on every error or if the caller abandons the write.
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

pub struct AtomicFile {
    target: PathBuf,
    temp: tempfile::NamedTempFile,
}

impl AtomicFile {
    pub fn new(target: &Path) -> io::Result<Self> {
        let parent = target
            .parent()
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(Self {
            target: target.to_owned(),
            temp: tempfile::NamedTempFile::new_in(parent)?,
        })
    }
    pub fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.temp.write_all(bytes)
    }
    pub fn publish(self, authorized: impl FnOnce() -> bool) -> io::Result<()> {
        self.temp.as_file().sync_all()?;
        if !authorized() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.temp.persist(self.target).map_err(|e| e.error)?;
        Ok(())
    }
}
