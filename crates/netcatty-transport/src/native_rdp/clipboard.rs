//! Session-scoped file offers. Never accept a path from the remote peer.
use super::*;
use crate::types::RemoteClipboardFile;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::atomic::AtomicU64,
};
use tokio::sync::oneshot;

const MAX_FILES: usize = 256;
const LIMIT: u32 = super::super::cliprdr_files::MAX_CLIPRDR_CHUNK_BYTES;
static GENERATION: AtomicU64 = AtomicU64::new(1);

pub(super) fn safe_label(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.ends_with(['.', ' '])
        && name.encode_utf16().count() < 260
        && !ironrdp_cliprdr::is_windows_device_name(name)
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}

pub(super) fn offers(files: &[FileDescriptor]) -> Vec<RemoteClipboardFile> {
    let generation = GENERATION.fetch_add(1, Ordering::Relaxed);
    files
        .iter()
        .take(MAX_FILES)
        .enumerate()
        .filter(|(_, f)| safe_label(&f.name))
        .map(|(index, f)| RemoteClipboardFile {
            generation,
            index,
            name: f.name.clone(),
            size: f.file_size,
            is_directory: f
                .attributes
                .is_some_and(|a| a.contains(ClipboardFileAttributes::DIRECTORY)),
        })
        .collect()
}

/// Hold opened regular files so replacing the selected pathname cannot disclose another file.
pub(super) struct LocalFiles(Vec<(File, FileDescriptor)>, Vec<u64>);
impl LocalFiles {
    pub fn open(paths: &[String]) -> Option<Self> {
        if paths.is_empty() || paths.len() > MAX_FILES {
            return None;
        }
        let mut files = Vec::new();
        for path in paths {
            let path = Path::new(path);
            let name = path.file_name()?.to_str()?;
            if !path.is_absolute() || !safe_label(name) || !path.symlink_metadata().ok()?.is_file()
            {
                return None;
            }
            let mut options = File::options();
            options.read(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
            }
            let file = options.open(path).ok()?;
            let meta = file.metadata().ok()?;
            if !meta.is_file() || meta.len() > u64::from(u32::MAX) {
                return None;
            }
            files.push((file, FileDescriptor::new(name).with_file_size(meta.len())));
        }
        Some(Self(files, vec![0; paths.len()]))
    }
    pub fn descriptors(&self) -> Vec<FileDescriptor> {
        self.0.iter().map(|(_, f)| f.clone()).collect()
    }
    pub fn progress(
        &mut self,
        req: &FileContentsRequest,
        bytes: usize,
    ) -> Option<crate::types::ClipboardUploadProgress> {
        if req.flags != FileContentsFlags::RANGE {
            return None;
        }
        let index = usize::try_from(req.index).ok()?;
        let high = self.1.get_mut(index)?;
        let end = req.position.checked_add(bytes as u64)?;
        if end <= *high {
            return None;
        }
        *high = end;
        Some(crate::types::ClipboardUploadProgress {
            name: self.0[index].1.name.clone(),
            count: self.0.len(),
            transferred: self.1.iter().sum(),
            total: self.0.iter().filter_map(|(_, d)| d.file_size).sum(),
        })
    }
    pub fn reply(&mut self, req: &FileContentsRequest) -> Option<FileContentsResponse<'static>> {
        let (file, desc) = self.0.get_mut(usize::try_from(req.index).ok()?)?;
        let size = desc.file_size?;
        if req.flags == FileContentsFlags::SIZE {
            return Some(FileContentsResponse::new_size_response(req.stream_id, size));
        }
        if req.flags != FileContentsFlags::RANGE || req.requested_size == 0 {
            return None;
        }
        let count = size
            .checked_sub(req.position)?
            .min(u64::from(req.requested_size.min(LIMIT)));
        let mut data = vec![0; count as usize];
        file.seek(SeekFrom::Start(req.position)).ok()?;
        file.read_exact(&mut data).ok()?;
        Some(FileContentsResponse::new_data_response(req.stream_id, data))
    }
}

#[derive(Default)]
pub(super) struct Downloads {
    pub offers: Vec<RemoteClipboardFile>,
    next: u32,
    pending: Option<(u32, u32, oneshot::Sender<Vec<u8>>)>,
}
impl Downloads {
    pub fn replace(&mut self, files: Vec<RemoteClipboardFile>) {
        self.pending = None;
        self.offers = files;
    }
    pub fn request(
        &mut self,
        generation: u64,
        index: usize,
        offset: u64,
        length: u32,
        respond: oneshot::Sender<Vec<u8>>,
    ) -> Option<FileContentsRequest> {
        let offer = self
            .offers
            .iter()
            .find(|v| v.generation == generation && v.index == index && !v.is_directory)?;
        if length > LIMIT
            || self
                .pending
                .as_ref()
                .is_some_and(|(_, _, tx)| !tx.is_closed())
            || respond.is_closed()
        {
            return None;
        }
        let size = length == 0;
        if size && offset != 0
            || !size
                && offer
                    .size
                    .is_some_and(|n| offset.saturating_add(length as u64) > n)
        {
            return None;
        }
        self.next = self.next.checked_add(1)?;
        self.pending = Some((self.next, length, respond));
        Some(FileContentsRequest {
            index: index.try_into().ok()?,
            stream_id: self.next,
            position: offset,
            flags: if size {
                FileContentsFlags::SIZE
            } else {
                FileContentsFlags::RANGE
            },
            requested_size: if size { 8 } else { length },
            data_id: None,
        })
    }
    pub fn finish(&mut self, stream: u32, bytes: Option<Vec<u8>>) {
        if !self.pending.as_ref().is_some_and(|p| p.0 == stream) {
            return;
        }
        let Some((_, length, tx)) = self.pending.take() else {
            return;
        };
        if let Some(data) = bytes.filter(|b| {
            if length == 0 {
                b.len() == 8
            } else {
                !b.is_empty() && b.len() <= length as usize
            }
        }) {
            let _ = tx.send(data);
        }
    }
}

#[cfg(test)]
#[path = "clipboard_tests.rs"]
mod tests;
