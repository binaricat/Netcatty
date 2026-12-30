use super::*;
use netcatty_transport::types::{RemoteDesktopEvent, TransportError};
use std::{cell::Cell, fs};

struct TestPeer(bool);

#[async_trait::async_trait]
impl RemoteDesktopSession for TestPeer {
    fn events(&self) -> async_channel::Receiver<RemoteDesktopEvent> {
        unreachable!()
    }
    async fn send_pointer(&self, _: u16, _: u16, _: u8, _: i16) -> Result<(), TransportError> {
        unreachable!()
    }
    async fn send_key(&self, _: u32, _: bool, _: Option<char>) -> Result<(), TransportError> {
        unreachable!()
    }
    async fn send_clipboard(&self, _: String) -> Result<(), TransportError> {
        unreachable!()
    }
    async fn request_resize(&self, _: u32, _: u32) -> Result<(), TransportError> {
        unreachable!()
    }
    async fn close(&self) -> Result<(), TransportError> {
        Ok(())
    }
    async fn clipboard_file_range(
        &self,
        generation: u64,
        index: usize,
        offset: u64,
        length: u32,
    ) -> Result<Vec<u8>, TransportError> {
        assert_eq!((generation, index), (4, 2));
        assert!(length <= 256 * 1024);
        if length == 0 {
            return Ok(300000u64.to_le_bytes().to_vec());
        }
        if self.0 {
            return Ok(vec![0; length as usize + 1]);
        }
        Ok((offset..offset + length as u64).map(|i| i as u8).collect())
    }
}
fn offer() -> RemoteClipboardFile {
    RemoteClipboardFile {
        generation: 4,
        index: 2,
        name: "remote.txt".into(),
        size: None,
        is_directory: false,
    }
}

#[tokio::test]
async fn clipboard_download_unknown_size_fetches_chunks_to_chosen_path() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("chosen");
    let progress = Cell::new(0);
    let result = download(
        &TestPeer(false),
        &offer(),
        &target,
        || true,
        |n, total| {
            assert_eq!(total, 300000);
            assert!(n > progress.get());
            progress.set(n);
        },
    )
    .await;
    assert_eq!(result, Ok(300000));
    assert_eq!(progress.get(), 300000);
    assert_eq!(
        fs::read(&target).unwrap(),
        (0..300000).map(|i| i as u8).collect::<Vec<_>>()
    );
    assert!(!dir.path().join("remote.txt").exists());
}
#[tokio::test]
async fn clipboard_download_cancellation_races_and_oversized_chunks_never_publish_partial_data() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("chosen");
    let valid = Cell::new(true);
    assert!(download(
        &TestPeer(false),
        &offer(),
        &target,
        || valid.get(),
        |_, _| valid.set(false)
    )
    .await
    .is_err());
    assert!(
        download(&TestPeer(true), &offer(), &target, || true, |_, _| {})
            .await
            .is_err()
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    assert!(download(
        &TestPeer(false),
        &offer(),
        &target,
        || true,
        |n, total| if n == total {
            fs::write(&target, b"keep").unwrap()
        }
    )
    .await
    .is_err());
    assert!(
        download(&TestPeer(false), &offer(), &target, || true, |_, _| {})
            .await
            .is_err()
    );
    assert_eq!(fs::read(&target).unwrap(), b"keep");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}
