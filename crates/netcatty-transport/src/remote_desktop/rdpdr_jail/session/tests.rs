use super::*;
use ironrdp_core::ReadCursor;
use ironrdp_rdpdr::pdu::efs::{CreateOptions, DesiredAccess, DeviceIoRequest};
use std::fs;

#[test]
fn drive_negotiation_requires_fresh_opt_in() {
    use crate::types::RdpConfig;
    let mut config = RdpConfig::default();
    assert!(!config.negotiate_drives);
    config.negotiate_drives = true;
    let mut saved = serde_json::to_value(config).unwrap();
    assert!(saved.get("negotiateDrives").is_none());
    saved["negotiateDrives"] = true.into();
    let restored: RdpConfig = serde_json::from_value(saved).unwrap();
    assert!(!restored.negotiate_drives);
}

#[test]
fn channel_announces_only_explicit_grants_and_removes_them() {
    use ironrdp_svc::SvcProcessor;
    use std::sync::Arc;
    let state = Arc::new(parking_lot::Mutex::new(Session::default()));
    let mut channel =
        ironrdp_rdpdr::Rdpdr::new(Box::new(Backend(state.clone())), "lab".into()).with_drives(None);
    let hello = [0x72, 0x44, 0x6e, 0x49, 1, 0, 12, 0, 0x34, 0x12, 0, 0];
    assert_eq!(channel.process(&hello).unwrap().len(), 2);
    let mut confirm = hello;
    confirm[2..4].copy_from_slice(&0x4343u16.to_le_bytes());
    channel.process(&confirm).unwrap();
    channel.process(&[0x72, 0x44, 0x4c, 0x55]).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let id = state.lock().grant(tmp.path(), Access::ReadOnly).unwrap();
    let announcement = channel.add_dynamic_drive(id, "NCRO".into()).unwrap();
    let bytes = announcement[0].encode_unframed_pdu().unwrap();
    assert_eq!(&bytes[12..16], &id.to_le_bytes());
    assert_eq!(&bytes[16..20], b"NCRO");
    let mut ack = vec![0x72, 0x44, 0x72, 0x64];
    ack.extend(id.to_le_bytes());
    ack.extend([0; 4]);
    channel.process(&ack).unwrap();
    state.lock().revoke(id);
    let removed = channel.remove_drive(id).unwrap();
    assert_eq!(
        &removed[0].encode_unframed_pdu().unwrap()[8..12],
        &id.to_le_bytes()
    );
    assert!(channel.add_dynamic_drive(id, "NCRO".into()).is_err());
    let mut channel = DriveChannel(channel);
    let mut read = b"rDRI".to_vec();
    read.extend([id, 42, 73, 3, 0, 8].into_iter().flat_map(u32::to_le_bytes));
    read.extend([0; 28]);
    let replies = channel.process(&read).unwrap();
    assert_eq!(replies.len(), 1);
    let bytes = replies[0].encode_unframed_pdu().unwrap();
    assert_eq!(&bytes[4..8], &id.to_le_bytes());
    assert_eq!(&bytes[8..12], &73u32.to_le_bytes());
    assert_eq!(
        &bytes[12..16],
        &super::super::STATUS_ACCESS_DENIED.to_le_bytes()
    );
    assert_eq!(&bytes[16..], &[0; 4]);
}

#[test]
fn missing_lookup_is_distinct_from_denied_create() {
    let tmp = tempfile::tempdir().unwrap();
    let mut session = Session::default();
    for access in [Access::ReadOnly, Access::ReadWrite] {
        let device = session.grant(tmp.path(), access).unwrap();
        let mut status = |path, create| {
            let mut request = open(device, path, create, 0);
            if let ServerDriveIoRequest::ServerCreateDriveRequest(r) = &mut request {
                if create {
                    r.desired_access = DesiredAccess::from_bits_retain(0x0016_019f);
                    r.create_options = CreateOptions::from_bits_retain(0x44);
                } else {
                    r.desired_access =
                        DesiredAccess::FILE_READ_ATTRIBUTES | DesiredAccess::SYNCHRONIZE;
                }
            }
            let response = session.response(request).unwrap();
            let bytes = ironrdp_core::encode_vec(&response).unwrap();
            u32::from_le_bytes(bytes[12..16].try_into().unwrap())
        };
        assert_eq!(status("\\reply.txt", false), 0xc000_000f);
        assert_eq!(
            status("..\\reply.txt", false),
            super::super::STATUS_ACCESS_DENIED
        );
        if matches!(access, Access::ReadWrite) {
            assert_eq!(status("\\reply.txt", true), 0);
        }
        assert_eq!(
            status("\\reply.txt", true),
            if matches!(access, Access::ReadWrite) {
                0xc000_0035
            } else {
                super::super::STATUS_ACCESS_DENIED
            }
        );
    }
}

mod dispositions;

#[test]
fn encoded_directory_completion_tracks_cursor_and_revoke() {
    use ironrdp_core::encode_vec;
    use ironrdp_rdpdr::pdu::efs::{FileInformationClassLevel, ServerDriveQueryDirectoryRequest};
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("seed.txt"), b"ok").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("seed.txt", tmp.path().join("alias")).unwrap();
    let mut s = Session::default();
    let device = s.grant(tmp.path(), Access::ReadOnly).unwrap();
    let bytes = encode_vec(&s.response(open(device, "\\", false, 1)).unwrap()).unwrap();
    assert_eq!(&bytes[4..8], &device.to_le_bytes());
    assert_eq!(&bytes[8..12], &13u32.to_le_bytes());
    let file = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
    let query = |s: &mut Session, initial_query| {
        let raw: Vec<_> = [device, file, 27, 12, 1]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        let req = ServerDriveIoRequest::ServerDriveQueryDirectoryRequest(
            ServerDriveQueryDirectoryRequest {
                device_io_request: DeviceIoRequest::decode(&mut ReadCursor::new(&raw)).unwrap(),
                file_info_class_lvl: FileInformationClassLevel::FILE_BOTH_DIRECTORY_INFORMATION,
                initial_query,
                path: "\\*".into(),
            },
        );
        encode_vec(&s.response(req).unwrap()).unwrap()
    };
    let first = query(&mut s, 1);
    assert_eq!(&first[8..12], &27u32.to_le_bytes());
    assert!(
        first.ends_with(
            &"seed.txt"
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        )
    );
    assert_eq!(&query(&mut s, 0)[12..16], &0x80000006u32.to_le_bytes());
    assert_eq!(first, query(&mut s, 1));
    s.revoke(device);
    assert_eq!(&query(&mut s, 0)[12..16], &0xc0000022u32.to_le_bytes());
}

// Feed the IronRDP decoder DR_DEVICE_IOREQUEST bodies, without a channel or FUSE.
fn request(device: u32, file: u32, major: u32, body: &[u8]) -> ServerDriveIoRequest {
    let mut bytes: Vec<_> = [device, file, 13, major, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    bytes.extend(body);
    let mut src = ReadCursor::new(&bytes);
    let header = DeviceIoRequest::decode(&mut src).unwrap();
    ServerDriveIoRequest::decode(header, &mut src).unwrap()
}

fn open(device: u32, path: &str, create: bool, options: u32) -> ServerDriveIoRequest {
    let path: Vec<_> = path
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let (access, disposition) = if create { (2, 2) } else { (1, 1) };
    let mut body: Vec<_> = [access, 0, 0, 0, 0, disposition, options, path.len() as u32]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    body.extend(path);
    request(device, 0, 0, &body)
}

fn io(device: u32, file: u32, write: bool) -> ServerDriveIoRequest {
    let mut body = vec![0; 32];
    body[0] = 3;
    body[4] = 1;
    if write {
        body.extend(b"xyz");
    }
    request(device, file, if write { 4 } else { 3 }, &body)
}

fn handle(session: &mut Session, req: ServerDriveIoRequest) -> u32 {
    let Completion::Opened(id) = session.dispatch(req).unwrap() else {
        panic!()
    };
    id
}

#[test]
fn device_and_session_boundaries_survive_regrant() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    fs::write(b.path().join("same"), b"before").unwrap();
    let mut s = Session::default();
    assert_eq!(s.dispatch(open(10, "same", true, 0)), Err(Denied));
    let rw = s.grant(a.path(), Access::ReadWrite).unwrap();
    let ro = s.grant(b.path(), Access::ReadOnly).unwrap();
    let writer = handle(&mut s, open(rw, "same", true, 0));
    assert_eq!(s.dispatch(io(rw, writer, true)), Ok(Completion::Written(3)));
    assert_eq!(fs::read(a.path().join("same")).unwrap(), b"\0xyz");
    let reader = handle(&mut s, open(rw, "same", false, 0));
    let other = handle(&mut s, open(ro, "same", false, 0));
    assert_eq!(
        s.dispatch(io(rw, reader, false)),
        Ok(Completion::Read(b"xyz".to_vec()))
    );
    assert_eq!(s.dispatch(io(rw, other, false)), Err(Denied));
    let mut peer = Session::default();
    let peer_drive = peer.grant(a.path(), Access::ReadWrite).unwrap();
    assert_eq!(peer.dispatch(io(rw, writer, true)), Err(Denied));
    assert_eq!(peer.dispatch(io(peer_drive, reader, false)), Err(Denied));
    s.revoke(rw);
    let fresh = s.grant(a.path(), Access::ReadWrite).unwrap();
    for device in [rw, fresh] {
        assert_eq!(s.dispatch(io(device, writer, true)), Err(Denied));
        assert_eq!(s.dispatch(io(device, reader, false)), Err(Denied));
    }
    assert_eq!(s.dispatch(open(rw, "later", true, 0)), Err(Denied));
    assert_eq!(
        s.dispatch(io(ro, other, false)),
        Ok(Completion::Read(b"efo".to_vec()))
    );
    assert_eq!(
        s.dispatch(request(ro, other, 2, &[0; 32])),
        Ok(Completion::Closed)
    );
    assert_eq!(s.dispatch(io(ro, other, false)), Err(Denied));
}

#[test]
fn read_only_rejects_creation_delete_on_close_and_direct_write() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("seed"), b"before").unwrap();
    let mut s = Session::default();
    let ro = s.grant(tmp.path(), Access::ReadOnly).unwrap();
    assert_eq!(s.dispatch(open(ro, "new", true, 0)), Err(Denied));
    assert_eq!(s.dispatch(open(ro, "seed", false, 0x1000)), Err(Denied));
    let file = handle(&mut s, open(ro, "seed", false, 0));
    assert_eq!(s.dispatch(io(ro, file, true)), Err(Denied));
    assert!(!tmp.path().join("new").exists());
    assert_eq!(fs::read(tmp.path().join("seed")).unwrap(), b"before");
}

#[test]
fn wildcard_and_subdirectory_enumeration_skips_symlinks() {
    use ironrdp_rdpdr::pdu::RdpdrPdu;
    use ironrdp_rdpdr::pdu::efs::{
        FileInformationClass, FileInformationClassLevel, ServerDriveQueryDirectoryRequest,
    };

    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("alpha.txt"), b"a").unwrap();
    fs::write(tmp.path().join("beta.log"), b"b").unwrap();
    fs::create_dir(tmp.path().join("sub")).unwrap();
    fs::write(tmp.path().join("sub/nested.txt"), b"n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/passwd", tmp.path().join("escape.txt")).unwrap();

    let mut s = Session::default();
    let device = s.grant(tmp.path(), Access::ReadOnly).unwrap();
    let root_id = handle(&mut s, open(device, "\\", false, 1));

    let collect_names = |s: &mut Session, file_id: u32, pattern: &str| -> Vec<String> {
        let mut names = Vec::new();
        let mut initial = 1u8;
        loop {
            let raw: Vec<_> = [device, file_id, 99, 12, 1]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect();
            let req = ServerDriveIoRequest::ServerDriveQueryDirectoryRequest(
                ServerDriveQueryDirectoryRequest {
                    device_io_request: DeviceIoRequest::decode(&mut ReadCursor::new(&raw)).unwrap(),
                    file_info_class_lvl: FileInformationClassLevel::FILE_NAMES_INFORMATION,
                    initial_query: initial,
                    path: pattern.into(),
                },
            );
            initial = 0;
            let RdpdrPdu::ClientDriveQueryDirectoryResponse(resp) = s.response(req).unwrap() else {
                panic!("expected query directory response");
            };
            match resp.buffer {
                Some(FileInformationClass::Names(n)) => names.push(n.file_name),
                None => break,
                other => panic!("unexpected buffer {other:?}"),
            }
        }
        names.sort();
        names
    };

    // Wildcard *.txt returns alpha.txt only (not beta.log, not escape.txt symlink)
    assert_eq!(collect_names(&mut s, root_id, "\\*.txt"), vec!["alpha.txt"]);
    // All entries includes regular files and subdirectory `sub`
    assert_eq!(
        collect_names(&mut s, root_id, "\\*"),
        vec!["alpha.txt", "beta.log", "sub"]
    );
    // Open subdirectory and enumerate inside it
    let sub_id = handle(&mut s, open(device, "\\sub", false, 1));
    assert_eq!(collect_names(&mut s, sub_id, "\\*"), vec!["nested.txt"]);
}

fn mk_header(device: u32, file: u32, major: u32) -> DeviceIoRequest {
    let raw: Vec<_> = [device, file, 50, major, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    DeviceIoRequest::decode(&mut ReadCursor::new(&raw)).unwrap()
}

fn pdu_status(pdu: &ironrdp_rdpdr::pdu::RdpdrPdu) -> u32 {
    let bytes = ironrdp_core::encode_vec(pdu).unwrap();
    u32::from_le_bytes(bytes[12..16].try_into().unwrap())
}

#[test]
fn volume_info_flush_and_set_information_rename_delete_truncate() {
    use ironrdp_rdpdr::pdu::RdpdrPdu;
    use ironrdp_rdpdr::pdu::efs::{
        DeviceFlushBuffersRequest, FileBasicInformation, FileDispositionInformation,
        FileEndOfFileInformation, FileInformationClass, FileRenameInformation,
        FileSystemInformationClassLevel, NtStatus, ServerDriveQueryVolumeInformationRequest,
        ServerDriveSetInformationRequest,
    };

    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("orig.txt"), b"0123456789").unwrap();

    let mut s = Session::default();
    let rw = s.grant(tmp.path(), Access::ReadWrite).unwrap();
    let ro = s.grant(tmp.path(), Access::ReadOnly).unwrap();

    // QueryVolumeInformation on all 5 classes
    for lvl in [
        FileSystemInformationClassLevel::FILE_FS_VOLUME_INFORMATION,
        FileSystemInformationClassLevel::FILE_FS_SIZE_INFORMATION,
        FileSystemInformationClassLevel::FILE_FS_FULL_SIZE_INFORMATION,
        FileSystemInformationClassLevel::FILE_FS_ATTRIBUTE_INFORMATION,
        FileSystemInformationClassLevel::FILE_FS_DEVICE_INFORMATION,
    ] {
        let req = ServerDriveIoRequest::ServerDriveQueryVolumeInformationRequest(
            ServerDriveQueryVolumeInformationRequest {
                device_io_request: mk_header(rw, 0, 10),
                fs_info_class_lvl: lvl,
            },
        );
        let RdpdrPdu::ClientDriveQueryVolumeInformationResponse(resp) = s.response(req).unwrap()
        else {
            panic!("expected volume info response");
        };
        assert_eq!(resp.device_io_reply.io_status, NtStatus::SUCCESS);
        assert!(resp.buffer.is_some());
    }

    // Create a writable file, flush it, truncate it, rename it, then mark delete-on-close
    let created = handle(&mut s, open(rw, "\\work.txt", true, 0));
    assert_eq!(
        s.dispatch(io(rw, created, true)),
        Ok(Completion::Written(3))
    );

    let flush_req = ServerDriveIoRequest::DeviceFlushBuffersRequest(DeviceFlushBuffersRequest {
        device_io_request: mk_header(rw, created, 9),
    });
    let RdpdrPdu::DeviceFlushBuffersResponse(flush_resp) = s.response(flush_req).unwrap() else {
        panic!("expected flush response");
    };
    assert_eq!(flush_resp.device_io_response.io_status, NtStatus::SUCCESS);

    // Basic info succeeds on RW
    let basic_req =
        ServerDriveIoRequest::ServerDriveSetInformationRequest(ServerDriveSetInformationRequest {
            device_io_request: mk_header(rw, created, 6),
            set_buffer: FileInformationClass::Basic(FileBasicInformation {
                creation_time: 0,
                last_access_time: 0,
                last_write_time: 0,
                change_time: 0,
                file_attributes: ironrdp_rdpdr::pdu::efs::FileAttributes::FILE_ATTRIBUTE_NORMAL,
            }),
        });
    assert_eq!(pdu_status(&s.response(basic_req).unwrap()), 0);

    // EndOfFile truncates file to 2 bytes
    let eof_req =
        ServerDriveIoRequest::ServerDriveSetInformationRequest(ServerDriveSetInformationRequest {
            device_io_request: mk_header(rw, created, 6),
            set_buffer: FileInformationClass::EndOfFile(FileEndOfFileInformation {
                end_of_file: 2,
            }),
        });
    assert_eq!(pdu_status(&s.response(eof_req).unwrap()), 0);
    assert_eq!(fs::metadata(tmp.path().join("work.txt")).unwrap().len(), 2);

    // Rename work.txt -> renamed.txt
    let rename_req =
        ServerDriveIoRequest::ServerDriveSetInformationRequest(ServerDriveSetInformationRequest {
            device_io_request: mk_header(rw, created, 6),
            set_buffer: FileInformationClass::Rename(FileRenameInformation {
                replace_if_exists: 0u8.into(),
                file_name: "\\renamed.txt".into(),
            }),
        });
    assert_eq!(pdu_status(&s.response(rename_req).unwrap()), 0);
    assert!(!tmp.path().join("work.txt").exists());
    assert!(tmp.path().join("renamed.txt").exists());

    // Delete-on-close disposition + close removes renamed.txt
    let disp_req =
        ServerDriveIoRequest::ServerDriveSetInformationRequest(ServerDriveSetInformationRequest {
            device_io_request: mk_header(rw, created, 6),
            set_buffer: FileInformationClass::Disposition(FileDispositionInformation {
                delete_pending: 1,
            }),
        });
    assert_eq!(pdu_status(&s.response(disp_req).unwrap()), 0);
    assert_eq!(
        s.dispatch(request(rw, created, 2, &[0; 32])),
        Ok(Completion::Closed)
    );
    assert!(!tmp.path().join("renamed.txt").exists());

    // Read-only share denies SetInformation
    let ro_file = handle(&mut s, open(ro, "\\orig.txt", false, 0));
    let ro_disp =
        ServerDriveIoRequest::ServerDriveSetInformationRequest(ServerDriveSetInformationRequest {
            device_io_request: mk_header(ro, ro_file, 6),
            set_buffer: FileInformationClass::Disposition(FileDispositionInformation {
                delete_pending: 1,
            }),
        });
    assert_eq!(
        pdu_status(&s.response(ro_disp).unwrap()),
        super::super::STATUS_ACCESS_DENIED
    );
}

#[cfg(unix)]
#[test]
fn permission_change_keeps_original_root_and_invalidates_previous_handles() {
    let tmp = tempfile::tempdir().unwrap();
    let before = tmp.path().join("selected");
    let moved = tmp.path().join("moved");
    fs::create_dir(&before).unwrap();
    let mut session = Session::default();
    let ro = session.grant(&before, Access::ReadOnly).unwrap();
    fs::rename(&before, &moved).unwrap();
    fs::create_dir(&before).unwrap();
    let write = session.change_access(ro, Access::ReadWrite).unwrap();
    assert!(session.drive(ro).is_err());
    let file = session
        .drive(write)
        .unwrap()
        .share
        .open("probe.txt", true)
        .unwrap();
    session.drive(write).unwrap().files.insert(15, file);
    assert!(!before.join("probe.txt").exists());
    assert!(moved.join("probe.txt").exists());
    let read = session.change_access(write, Access::ReadOnly).unwrap();
    assert!(session.drive(write).is_err());
    let drive = session.drive(read).unwrap();
    assert!(drive.files.is_empty());
    assert!(drive.share.open("new.txt", true).is_err());
}

#[test]
fn directory_delete_on_close_reports_failure_and_allows_an_open_mkdir_handle() {
    use ironrdp_rdpdr::pdu::efs::{
        FileDispositionInformation, FileInformationClass, ServerDriveSetInformationRequest,
    };
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::default();
    let rw = s.grant(tmp.path(), Access::ReadWrite).unwrap();
    let mkdir = handle(&mut s, open(rw, "sub", true, 0x21));
    let remove_dir = |s: &mut Session| {
        let dir = handle(s, open(rw, "sub", false, 0x20));
        let disposition = ServerDriveIoRequest::ServerDriveSetInformationRequest(
            ServerDriveSetInformationRequest {
                device_io_request: mk_header(rw, dir, 6),
                set_buffer: FileInformationClass::Disposition(FileDispositionInformation {
                    delete_pending: 1,
                }),
            },
        );
        assert_eq!(pdu_status(&s.response(disposition).unwrap()), 0);
        pdu_status(&s.response(request(rw, dir, 2, &[0; 32])).unwrap())
    };
    let child = tmp.path().join("sub/child");
    fs::write(&child, b"keep").unwrap();
    assert_eq!(remove_dir(&mut s), super::super::STATUS_ACCESS_DENIED);
    assert_eq!(fs::read(&child).unwrap(), b"keep");
    fs::remove_file(child).unwrap();
    assert_eq!(remove_dir(&mut s), 0);
    // Windows may defer removal until the last handle closes.
    s.dispatch(request(rw, mkdir, 2, &[0; 32])).unwrap();
    assert!(!tmp.path().join("sub").try_exists().unwrap());
}

#[test]
fn drive_metadata_matches_directory_queries_and_protects_file_length() {
    use ironrdp_rdpdr::pdu::{RdpdrPdu, efs::*};
    use std::time::{Duration, UNIX_EPOCH};
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::default();
    let device = s.grant(tmp.path(), Access::ReadWrite).unwrap();
    let file = handle(&mut s, open(device, "\\.work", true, 0));
    s.dispatch(io(device, file, true)).unwrap();
    let path = tmp.path().join(".work");
    let header = |id, major, minor| {
        let raw: Vec<_> = [device, id, 50, major, minor]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        DeviceIoRequest::decode(&mut ReadCursor::new(&raw)).unwrap()
    };
    let set = |s: &mut Session, set_buffer| {
        let req = ServerDriveIoRequest::ServerDriveSetInformationRequest(
            ServerDriveSetInformationRequest {
                device_io_request: header(file, 6, 0),
                set_buffer,
            },
        );
        let bytes = ironrdp_core::encode_vec(&s.response(req).unwrap()).unwrap();
        u32::from_le_bytes(bytes[12..16].try_into().unwrap())
    };
    for allocation_size in [0, 4096] {
        assert_eq!(
            set(
                &mut s,
                FileInformationClass::Allocation(FileAllocationInformation { allocation_size })
            ),
            0
        );
        assert_eq!(fs::metadata(&path).unwrap().len(), 4);
    }
    assert_eq!(
        set(
            &mut s,
            FileInformationClass::EndOfFile(FileEndOfFileInformation { end_of_file: -1 })
        ),
        0xc000000d
    );
    assert_eq!(fs::metadata(&path).unwrap().len(), 4);
    const STAMP: i64 = 133_444_736_001_230_000;
    let times = |write| {
        FileInformationClass::Basic(FileBasicInformation {
            creation_time: 0,
            last_access_time: -1,
            last_write_time: write,
            change_time: 0,
            file_attributes: FileAttributes::FILE_ATTRIBUTE_NORMAL,
        })
    };
    #[cfg(windows)]
    {
        let attributes = |id| {
            let mut req = open(id, "\\.work", false, 0);
            if let ServerDriveIoRequest::ServerCreateDriveRequest(r) = &mut req {
                r.desired_access = DesiredAccess::FILE_WRITE_ATTRIBUTES;
            }
            req
        };
        let metadata = handle(&mut s, attributes(device));
        let req = ServerDriveIoRequest::ServerDriveSetInformationRequest(
            ServerDriveSetInformationRequest {
                device_io_request: header(metadata, 6, 0),
                set_buffer: times(STAMP),
            },
        );
        assert_eq!(pdu_status(&s.response(req).unwrap()), 0);
        assert_eq!(
            fs::metadata(&path).unwrap().modified().unwrap(),
            UNIX_EPOCH + Duration::from_millis(1_700_000_000_123)
        );
        assert_eq!(s.dispatch(io(device, metadata, true)), Err(Denied));
        assert_eq!(s.dispatch(io(device, metadata, false)), Err(Denied));
        let ro = s.grant(tmp.path(), Access::ReadOnly).unwrap();
        assert_eq!(s.dispatch(attributes(ro)), Err(Denied));
    }
    for write in [STAMP, 0, -1] {
        assert_eq!(set(&mut s, times(write)), 0);
        assert_eq!(
            fs::metadata(&path).unwrap().modified().unwrap(),
            UNIX_EPOCH + Duration::from_millis(1_700_000_000_123)
        );
    }
    let query = |s: &mut Session, file_info_class_lvl| {
        let req = ServerDriveIoRequest::ServerDriveQueryInformationRequest(
            ServerDriveQueryInformationRequest {
                device_io_request: header(file, 5, 0),
                file_info_class_lvl,
            },
        );
        let RdpdrPdu::ClientDriveQueryInformationResponse(info) = s.response(req).unwrap() else {
            panic!()
        };
        info.buffer.unwrap()
    };
    let FileInformationClass::Basic(info) =
        query(&mut s, FileInformationClassLevel::FILE_BASIC_INFORMATION)
    else {
        panic!()
    };
    assert_eq!(info.last_write_time, STAMP);
    assert!(info.creation_time > 0 && info.change_time > 0);
    assert!(
        info.file_attributes.contains(
            FileAttributes::FILE_ATTRIBUTE_HIDDEN | FileAttributes::FILE_ATTRIBUTE_ARCHIVE
        )
    );
    let FileInformationClass::Standard(info) =
        query(&mut s, FileInformationClassLevel::FILE_STANDARD_INFORMATION)
    else {
        panic!()
    };
    assert_eq!((info.end_of_file, info.allocation_size), (4, 4096));

    let dir = handle(&mut s, open(device, "\\", false, 1));
    for file_info_class_lvl in [
        FileInformationClassLevel::FILE_BOTH_DIRECTORY_INFORMATION,
        FileInformationClassLevel::FILE_FULL_DIRECTORY_INFORMATION,
        FileInformationClassLevel::FILE_DIRECTORY_INFORMATION,
    ] {
        let req = ServerDriveIoRequest::ServerDriveQueryDirectoryRequest(
            ServerDriveQueryDirectoryRequest {
                device_io_request: header(dir, 12, 1),
                file_info_class_lvl,
                initial_query: 1,
                path: "\\*".into(),
            },
        );
        let bytes = ironrdp_core::encode_vec(&s.response(req).unwrap()).unwrap();
        assert_eq!(&bytes[44..52], &STAMP.to_le_bytes());
        assert_eq!(&bytes[60..68], &4i64.to_le_bytes());
        assert_eq!(&bytes[68..76], &4096i64.to_le_bytes());
    }
}

#[test]
fn existing_edits_and_new_directories_obey_grant_and_handle_access() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("seed"), b"before").unwrap();
    let mut s = Session::default();
    let ro = s.grant(tmp.path(), Access::ReadOnly).unwrap();
    let edit = |device, path, bits| {
        let mut req = open(device, path, false, 0x20);
        if let ServerDriveIoRequest::ServerCreateDriveRequest(r) = &mut req {
            r.desired_access = DesiredAccess::from_bits_retain(bits);
        }
        req
    };
    let mkdir = |device, path| {
        let mut req = open(device, path, true, 0x21);
        if let ServerDriveIoRequest::ServerCreateDriveRequest(r) = &mut req {
            r.desired_access = DesiredAccess::from_bits_retain(0x0016_019f);
        }
        req
    };
    let update = 0x0010_0013;
    assert_eq!(s.dispatch(edit(ro, "seed", update)), Err(Denied));
    assert_eq!(s.dispatch(mkdir(ro, "sub")), Err(Denied));
    let rw = s.change_access(ro, Access::ReadWrite).unwrap();
    let id = handle(&mut s, edit(rw, "seed", update));
    assert_eq!(
        s.dispatch(io(rw, id, false)),
        Ok(Completion::Read(b"efo".to_vec()))
    );
    assert_eq!(s.dispatch(io(rw, id, true)), Ok(Completion::Written(3)));
    assert_eq!(fs::read(tmp.path().join("seed")).unwrap(), b"bxyzre");
    let writer = handle(&mut s, edit(rw, "seed", 2));
    assert_eq!(s.dispatch(io(rw, writer, false)), Err(Denied));
    assert!(s.dispatch(edit(rw, "absent", update)).is_err());
    assert!(s.dispatch(open(rw, "seed", true, 0)).is_err());
    assert_eq!(fs::read(tmp.path().join("seed")).unwrap(), b"bxyzre");
    handle(&mut s, mkdir(rw, "sub"));
    assert!(tmp.path().join("sub").is_dir());
    handle(&mut s, open(rw, "sub", false, 0));
    assert!(s.dispatch(open(rw, "sub", false, 0x40)).is_err());
    assert!(s.dispatch(mkdir(rw, "sub")).is_err());
    assert!(s.dispatch(mkdir(rw, "../escape")).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("sub", tmp.path().join("alias")).unwrap();
        assert!(s.dispatch(mkdir(rw, "alias/child")).is_err());
        fs::hard_link(tmp.path().join("seed"), tmp.path().join("link")).unwrap();
        assert!(s.dispatch(edit(rw, "link", update)).is_err());
    }
    s.revoke(rw);
    assert_eq!(s.dispatch(io(rw, id, true)), Err(Denied));
}
