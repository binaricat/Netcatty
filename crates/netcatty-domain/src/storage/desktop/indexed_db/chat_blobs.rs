//! Chromium external value wrappers. The origin lock spans file creation,
//! publication of the WriteBatch and retirement of superseded files.
use super::*;
use live::{put_int, put_string};
use std::io::Write;

pub(super) const MIME: &str = "application/vnd.blink-idb-value-wrapper";

pub(super) fn path(level: &Path, db: u8, n: usize) -> PathBuf {
    level
        .with_extension("blob")
        .join(format!("{db:x}/{:02x}/{n:x}", (n >> 8) & 255))
}

#[derive(Default)]
pub(super) struct Files {
    created: Vec<PathBuf>,
    retired: Vec<PathBuf>,
    next: Option<usize>,
    pub(super) published: bool,
}

impl Files {
    pub(super) fn retire(&mut self, level: &Path, rows: &Rows, key: &[u8]) -> Result<()> {
        let mut link = rows[key].as_slice();
        ensure(byte(&mut link)? == 0)?;
        let n = varint(&mut link)?;
        ensure(n >= 2 && string(&mut link)? == MIME)?;
        varint(&mut link)?;
        ensure(link.is_empty())?;
        // A damaged duplicate link must not turn an edit into deletion of
        // another session's file. Only retire a uniquely referenced wrapper.
        let shared = rows.iter().any(|(other, bytes)| {
            if other == key || other.get(1) != Some(&key[1]) || other.get(3) != Some(&3) {
                return false;
            }
            let mut raw = bytes.as_slice();
            byte(&mut raw).is_err() || varint(&mut raw).is_ok_and(|number| number == n)
        });
        if !shared {
            self.retired.push(path(level, key[1], n));
        }
        Ok(())
    }

    pub(super) fn stage(
        &mut self,
        level: &Path,
        db: u8,
        counter: Option<&Vec<u8>>,
        wire: &[u8],
        wrapper: &mut Vec<u8>,
    ) -> Result<Vec<u8>> {
        let mut n = match self.next {
            Some(next) => next,
            None => {
                let mut raw = counter.map_or(&[2][..], Vec::as_slice);
                let next = varint(&mut raw)?;
                ensure(raw.is_empty() && next >= 2)?;
                next
            }
        };
        // Never truncate an existing file, including an orphan left by a crash.
        loop {
            ensure(n < i64::MAX as usize)?;
            let file = path(level, db, n);
            for dir in file
                .ancestors()
                .skip(1)
                .take(3)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                if !dir.try_exists().map_err(|_| ())? {
                    fs::create_dir(dir).map_err(|_| ())?;
                    #[cfg(unix)]
                    File::open(dir.parent().ok_or(())?)
                        .and_then(|f| f.sync_all())
                        .map_err(|_| ())?;
                }
                check_directory(dir)?;
            }
            let mut out = match File::create_new(&file) {
                Ok(out) => out,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    n += 1;
                    continue;
                }
                Err(_) => return Err(()),
            };
            self.created.push(file.clone());
            out.write_all(wire)
                .and_then(|_| out.sync_all())
                .map_err(|_| ())?;
            #[cfg(unix)]
            File::open(file.parent().ok_or(())?)
                .and_then(|f| f.sync_all())
                .map_err(|_| ())?;
            break;
        }
        self.next = Some(n + 1);
        wrapper.extend([0xff, 0x11, 1]);
        put_int(wrapper, wire.len());
        wrapper.push(0);
        let mut link = vec![0];
        put_int(&mut link, n);
        put_string(&mut link, MIME);
        put_int(&mut link, wire.len());
        Ok(link)
    }

    pub(super) fn counter(&self) -> Option<Vec<u8>> {
        self.next.map(|n| {
            let mut bytes = Vec::new();
            put_int(&mut bytes, n);
            bytes
        })
    }

    pub(super) fn finish(self) {
        for file in &self.retired {
            let _ = fs::remove_file(file);
        }
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        if !self.published {
            for file in &self.created {
                let _ = fs::remove_file(file);
            }
        }
    }
}
