use super::*;

#[test]
fn clipboard_file_range_roundtrip_holds_open_regular_files_and_keeps_original_indices() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hello.txt");
    std::fs::write(&path, b"abcdef").unwrap();
    let mut sender = LocalFiles::open(&[path.to_str().unwrap().into()]).unwrap();
    std::fs::rename(&path, dir.path().join("renamed")).unwrap();
    std::fs::write(&path, b"SECRET").unwrap();
    let mut receiver = Downloads::default();
    receiver.replace(offers(&sender.descriptors()));
    let generation = receiver.offers[0].generation;
    for (pos, len, expected) in [(0, 0, 6u64.to_le_bytes().to_vec()), (1, 3, b"bcd".to_vec())] {
        let (tx, mut rx) = oneshot::channel();
        let req = receiver.request(generation, 0, pos, len, tx).unwrap();
        let response = sender.reply(&req).unwrap();
        receiver.finish(response.stream_id() + 1, Some(vec![42]));
        receiver.finish(response.stream_id(), Some(response.data().to_vec()));
        assert_eq!(rx.try_recv().unwrap(), expected);
    }
    assert!(LocalFiles::open(&[dir.path().to_str().unwrap().into()]).is_none());
    #[cfg(unix)]
    {
        let link = dir.path().join("alias");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(LocalFiles::open(&[link.to_str().unwrap().into()]).is_none());
    }
}

#[test]
fn clipboard_files_reject_stale_out_of_range_oversized_and_unsolicited_data() {
    let mut d = Downloads::default();
    let file = FileDescriptor::new("ok").with_file_size(100);
    let files = offers(&[
        FileDescriptor::new("../bad"),
        file.clone(),
        FileDescriptor::new("folder").with_attributes(ClipboardFileAttributes::DIRECTORY),
    ]);
    let g = files[0].generation;
    assert_eq!(files[0].index, 1);
    d.replace(files);
    for (gen, i, pos, len) in [
        (g, 0, 0, 1),
        (g, 2, 0, 1),
        (g, 1, 99, 2),
        (g, 1, 0, LIMIT + 1),
        (g + 1, 1, 0, 1),
    ] {
        let (tx, _rx) = oneshot::channel();
        assert!(d.request(gen, i, pos, len, tx).is_none());
    }
    let (tx, mut rx) = oneshot::channel();
    let r = d.request(g, 1, 0, 1, tx).unwrap();
    d.finish(r.stream_id, Some(vec![1, 2]));
    assert!(rx.try_recv().is_err());
    let (tx, mut rx) = oneshot::channel();
    let stale = d.request(g, 1, 0, 1, tx).unwrap();
    d.replace(offers(&[file]));
    d.finish(stale.stream_id, Some(vec![1]));
    assert!(rx.try_recv().is_err());
    for name in [
        "../x",
        "C:\\secret",
        "x:zone",
        "CON",
        ".hidden",
        "foo\n",
        "x\u{202e}txt",
        "x/evil",
    ] {
        assert!(!safe_label(name));
    }
}

#[test]
fn clipboard_files_prefer_advertised_descriptor_over_text() {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut clip = TextClipboard::new(tx, async_channel::unbounded().0);
    let id = ClipboardFormatId::new(0xcddd);
    clip.on_remote_copy(&[
        ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT),
        ClipboardFormat::new(id).with_name(ClipboardFormatName::new("FileGroupDescriptorW")),
    ]);
    assert!(matches!(rx.try_recv(),Ok(ClipCommand::Request(fmt)) if fmt==id));
    clip.on_remote_file_list(&[FileDescriptor::new("one")], None);
    assert!(matches!(rx.try_recv(),Ok(ClipCommand::Remote(files)) if files[0].name=="one"));
}

#[test]
fn clipboard_upload_tracks_per_file_high_water_marks_across_retries() {
    let dir = tempfile::tempdir().unwrap();
    let paths: Vec<_> = ["a", "b"]
        .map(|name| {
            let p = dir.path().join(name);
            std::fs::write(&p, b"abcdef").unwrap();
            p.to_str().unwrap().to_string()
        })
        .into();
    let mut local = LocalFiles::open(&paths).unwrap();
    let mut req = FileContentsRequest {
        index: 0,
        position: 0,
        requested_size: 3,
        stream_id: 1,
        flags: FileContentsFlags::RANGE,
        data_id: None,
    };
    let first = local.progress(&req, 3).unwrap();
    assert_eq!((first.transferred, first.total, first.count), (3, 12, 2));
    assert!(local.progress(&req, 3).is_none());
    req.index = 1;
    assert_eq!(local.progress(&req, 3).unwrap().transferred, 6);
    req.position = 3;
    assert_eq!(local.progress(&req, 3).unwrap().transferred, 9);
    req.index = 0;
    assert_eq!(local.progress(&req, 3).unwrap().transferred, 12);
}

#[test]
fn clipboard_files_ironrdp_negotiates_and_delivers_wire_request_only_after_offer() {
    use ironrdp_svc::SvcProcessor;
    fn receive(channel: &mut CliprdrClient, pdu: ClipboardPdu<'_>) {
        channel
            .process(&ironrdp_core::encode_vec(&pdu).unwrap())
            .unwrap();
    }
    let (tx, mut rx) = mpsc::unbounded_channel();
    let backend = TextClipboard::new(tx, async_channel::unbounded().0);
    let flags = backend.client_capabilities();
    let mut client = CliprdrClient::new(Box::new(backend));
    receive(
        &mut client,
        ClipboardPdu::Capabilities(Capabilities::new(ClipboardProtocolVersion::V2, flags)),
    );
    receive(&mut client, ClipboardPdu::MonitorReady);
    assert!(matches!(rx.try_recv(), Ok(ClipCommand::Offer)));
    client.initiate_copy(&[]).unwrap();
    receive(
        &mut client,
        ClipboardPdu::FormatListResponse(FormatListResponse::Ok),
    );
    let request = || {
        ClipboardPdu::FileContentsRequest(FileContentsRequest {
            stream_id: 7,
            index: 0,
            flags: FileContentsFlags::RANGE,
            position: 1,
            requested_size: 2,
            data_id: None,
        })
    };
    receive(&mut client, request());
    assert!(rx.try_recv().is_err());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    std::fs::write(&path, b"1234").unwrap();
    let mut files = LocalFiles::open(&[path.to_str().unwrap().to_owned()]).unwrap();
    client.initiate_file_copy(files.descriptors()).unwrap();
    receive(
        &mut client,
        ClipboardPdu::FormatListResponse(FormatListResponse::Ok),
    );
    receive(&mut client, request());
    let ClipCommand::File(req) = rx.try_recv().unwrap() else {
        panic!("expected a file request")
    };
    let reply = files.reply(&req).unwrap();
    assert_eq!(reply.data(), b"23");
    client.submit_file_contents(reply).unwrap();

    let id = ClipboardFormatId::new(0xc00a);
    let formats = [ClipboardFormat::new(id).with_name(ClipboardFormatName::FILE_LIST)];
    receive(
        &mut client,
        ClipboardPdu::FormatList(FormatList::new_unicode(&formats, true).unwrap()),
    );
    let ClipCommand::Request(format) = rx.try_recv().unwrap() else {
        panic!("expected a descriptor request")
    };
    client.initiate_paste(format).unwrap();
    let files = PackedFileList {
        files: vec![FileDescriptor::new("example.bin").with_file_size(4)],
    };
    receive(
        &mut client,
        ClipboardPdu::FormatDataResponse(FormatDataResponse::new_file_list(&files).unwrap()),
    );
    let ClipCommand::Remote(offers) = rx.try_recv().unwrap() else {
        panic!("expected a remote file list")
    };
    let generation = offers[0].generation;
    let mut d = Downloads::default();
    d.replace(offers);
    let (tx, mut result) = oneshot::channel();
    let request = d.request(generation, 0, 0, 4, tx).unwrap();
    let stream = request.stream_id;
    client.request_file_contents(request).unwrap();
    receive(
        &mut client,
        ClipboardPdu::FileContentsResponse(FileContentsResponse::new_data_response(
            stream,
            b"abcd".to_vec(),
        )),
    );
    let ClipCommand::Response(id, bytes) = rx.try_recv().unwrap() else {
        panic!("expected remote bytes")
    };
    d.finish(id, bytes);
    assert_eq!(result.try_recv().unwrap(), b"abcd");
}
