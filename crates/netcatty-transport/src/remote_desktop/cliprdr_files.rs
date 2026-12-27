//! CLIPRDR `CB_FILECONTENTS` range replies (`rdpFileContents`).
//!
//! The peer asks for either the 8-byte file size or a byte range. Replies never
//! exceed the requested length, so a large file is transferred in chunks.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub const MAX_CLIPRDR_CHUNK_BYTES: u32 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileContentsPayload {
    Size(u64),
    Range(Vec<u8>),
}

pub fn slice_file_bytes(bytes: &[u8], size_request: bool, position: u64, requested: u32) -> FileContentsPayload {
    if size_request {
        return FileContentsPayload::Size(bytes.len() as u64);
    }
    let start = usize::try_from(position).unwrap_or(usize::MAX).min(bytes.len());
    let len = (requested.min(MAX_CLIPRDR_CHUNK_BYTES) as usize).min(bytes.len().saturating_sub(start));
    FileContentsPayload::Range(bytes[start..start + len].to_vec())
}

pub fn read_staged_file(path: &Path, size_request: bool, position: u64, requested: u32) -> std::io::Result<FileContentsPayload> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    if size_request {
        return Ok(FileContentsPayload::Size(len));
    }
    if position > len {
        return Ok(FileContentsPayload::Range(Vec::new()));
    }
    let available = len - position;
    let take = u64::from(requested.min(MAX_CLIPRDR_CHUNK_BYTES)).min(available) as usize;
    file.seek(SeekFrom::Start(position))?;
    let mut buf = vec![0u8; take];
    file.read_exact(&mut buf)?;
    Ok(FileContentsPayload::Range(buf))
}

/// Encode local file paths into an MS-RDPECLIP `CLIPRDR_FILELIST` (`FileGroupDescriptorW`)
/// payload: 4-byte `cItems` followed by 592-byte `FILEDESCRIPTORW` entries.
pub fn encode_file_group_descriptor_w(paths: &[String]) -> Vec<u8> {
    const FD_ATTRIBUTES: u32 = 0x0000_0004;
    const FD_FILESIZE: u32 = 0x0000_0040;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;
    const ENTRY_SIZE: usize = 592;

    let mut out = Vec::with_capacity(4 + paths.len() * ENTRY_SIZE);
    out.extend_from_slice(&(paths.len() as u32).to_le_bytes());
    for raw in paths {
        let path = Path::new(raw);
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(raw.as_str());
        let mut entry = [0u8; ENTRY_SIZE];
        entry[0..4].copy_from_slice(&(FD_ATTRIBUTES | FD_FILESIZE).to_le_bytes());
        // reserved1: bytes 4..36 (zeros)
        entry[36..40].copy_from_slice(&FILE_ATTRIBUTE_NORMAL.to_le_bytes());
        // reserved2: bytes 40..56 (zeros), lastWriteTime: bytes 56..64 (zeros)
        entry[64..68].copy_from_slice(&((size >> 32) as u32).to_le_bytes());
        entry[68..72].copy_from_slice(&((size & 0xFFFF_FFFF) as u32).to_le_bytes());
        // cFileName: 260 UTF-16LE code units (520 bytes) at offset 72, NUL-terminated.
        for (idx, unit) in name.encode_utf16().take(259).enumerate() {
            let off = 72 + idx * 2;
            entry[off..off + 2].copy_from_slice(&unit.to_le_bytes());
        }
        out.extend_from_slice(&entry);
    }
    out
}

/// Wrap a Windows `CF_DIB` (`BITMAPINFOHEADER` + pixel data) into a standard BMP file
/// with a 14-byte `BITMAPFILEHEADER` so downstream image decoders can read it directly.
pub fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let header_size = u32::from_le_bytes(dib[0..4].try_into().ok()?);
    if header_size < 40 || (header_size as usize) > dib.len() {
        return None;
    }
    let bpp = u16::from_le_bytes(dib[14..16].try_into().ok()?);
    let compression = u32::from_le_bytes(dib[16..20].try_into().ok()?);
    let clr_used = u32::from_le_bytes(dib[32..36].try_into().ok()?);
    let palette_entries = if clr_used > 0 {
        clr_used
    } else if bpp <= 8 {
        1u32 << bpp
    } else {
        0
    };
    let mask_bytes = if header_size == 40 && compression == 3 {
        12u32
    } else {
        0
    };
    let pixel_offset = 14u32
        .checked_add(header_size)?
        .checked_add(palette_entries.checked_mul(4)?)?
        .checked_add(mask_bytes)?;
    let total_size = 14u32.checked_add(u32::try_from(dib.len()).ok()?)?;
    let mut bmp = Vec::with_capacity(total_size as usize);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&total_size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&pixel_offset.to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_contents_are_chunked_by_the_requested_range() {
        let bytes = b"abcdefghijklmnopqrstuvwxyz";
        assert_eq!(slice_file_bytes(bytes, true, 0, 8), FileContentsPayload::Size(26));
        assert_eq!(
            slice_file_bytes(bytes, false, 3, 4),
            FileContentsPayload::Range(b"defg".to_vec())
        );
        assert_eq!(
            slice_file_bytes(bytes, false, 24, 100),
            FileContentsPayload::Range(b"yz".to_vec())
        );
        let dir = std::env::temp_dir().join(format!("nct-clip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("clip.txt");
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(read_staged_file(&path, false, 0, 3).unwrap(), FileContentsPayload::Range(b"abc".to_vec()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn encodes_file_group_descriptor_w_and_wraps_cf_dib() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("hello.bin");
        std::fs::write(&p, b"12345").unwrap();
        let fgd = encode_file_group_descriptor_w(&[p.to_string_lossy().into_owned()]);
        assert_eq!(fgd.len(), 4 + 592);
        assert_eq!(u32::from_le_bytes(fgd[0..4].try_into().unwrap()), 1);
        // fileSizeLow at offset 4 + 68 = 72
        assert_eq!(u32::from_le_bytes(fgd[72..76].try_into().unwrap()), 5);
        // UTF-16LE filename starts at offset 4 + 72 = 76
        let name_utf16: Vec<u16> = fgd[76..76 + 18]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(String::from_utf16(&name_utf16).unwrap(), "hello.bin");

        // Minimal 1x1 24-bit CF_DIB (40-byte BITMAPINFOHEADER + 4-byte padded row)
        let mut dib = vec![0u8; 44];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib[8..12].copy_from_slice(&1i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        let bmp = dib_to_bmp(&dib).unwrap();
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(u32::from_le_bytes(bmp[2..6].try_into().unwrap()), 58);
        assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 54);
        assert!(dib_to_bmp(&[0u8; 10]).is_none());
    }
}
