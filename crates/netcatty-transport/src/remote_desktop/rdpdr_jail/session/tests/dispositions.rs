use super::*;
use ironrdp_rdpdr::pdu::efs::CreateDisposition as D;
use PathJailError::Denied;

fn create_request(
    device: u32,
    path: &str,
    mode: D,
    flags: u32,
    desired: u32,
) -> ServerDriveIoRequest {
    let mut request = open(device, path, false, flags);
    if let ServerDriveIoRequest::ServerCreateDriveRequest(req) = &mut request {
        req.create_disposition = mode;
        req.desired_access = DesiredAccess::from_bits_retain(desired);
    }
    request
}

#[test]
fn all_six_dispositions_match_electron_wire_results_and_contents() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::default();
    let rw = s.grant(tmp.path(), Access::ReadWrite).unwrap();
    for exists in [false, true] {
        for (index, disposition) in [
            D::FILE_SUPERSEDE,
            D::FILE_OPEN,
            D::FILE_CREATE,
            D::FILE_OPEN_IF,
            D::FILE_OVERWRITE,
            D::FILE_OVERWRITE_IF,
        ]
        .into_iter()
        .enumerate()
        {
            let name = format!("case{exists}{index}");
            let file = tmp.path().join(&name);
            if exists {
                fs::write(&file, b"seed").unwrap();
            }
            let request = create_request(rw, &name, disposition, 0x40, 3);
            let bytes = ironrdp_core::encode_vec(&s.response(request).unwrap()).unwrap();
            let status = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
            let id = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
            let expected = match (exists, index) {
                (false, 1 | 4) => 0xc000_0034,
                (true, 2) => 0xc000_0035,
                _ => 0,
            };
            assert_eq!(status, expected, "{name}");
            assert_eq!(status == 0, id != 0);
            let info = if exists {
                [0, 1, 0, 1, 3, 3]
            } else {
                [2, 0, 2, 2, 0, 2]
            };
            assert_eq!(bytes[20], info[index], "{name}");
            if expected == 0xc000_0034 {
                assert!(!file.exists());
                continue;
            }
            let retained = exists && (1..=3).contains(&index);
            assert_eq!(
                fs::read(&file).unwrap(),
                if retained { &b"seed"[..] } else { &[] }
            );
            if status == 0 {
                assert_eq!(s.dispatch(io(rw, id, true)), Ok(Completion::Written(3)));
                assert_eq!(
                    s.dispatch(io(rw, id, false)),
                    Ok(Completion::Read(b"xyz".to_vec()))
                );
            }
        }
    }
}

#[test]
fn open_if_obeys_types_grant_and_existing_directories() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("seed"), b"original").unwrap();
    let mut s = Session::default();
    let ro = s.grant(tmp.path(), Access::ReadOnly).unwrap();
    handle(&mut s, create_request(ro, "seed", D::FILE_OPEN_IF, 0, 1));
    assert!(s
        .dispatch(create_request(ro, "absent", D::FILE_OPEN_IF, 0, 1))
        .is_err());
    assert!(!tmp.path().join("absent").exists());
    for d in [D::FILE_OVERWRITE, D::FILE_SUPERSEDE, D::FILE_OVERWRITE_IF] {
        assert_eq!(s.dispatch(create_request(ro, "seed", d, 0, 1)), Err(Denied));
    }
    let rw = s.change_access(ro, Access::ReadWrite).unwrap();
    for _ in 0..2 {
        handle(&mut s, create_request(rw, "child", D::FILE_OPEN_IF, 1, 3));
    }
    assert!(tmp.path().join("child").is_dir());
    for (name, flags) in [
        ("child", 0x40),
        ("seed", 1),
        ("seed", 0x41),
        ("seed", 0x1000),
        ("../seed", 0),
    ] {
        assert!(s
            .dispatch(create_request(rw, name, D::FILE_OVERWRITE_IF, flags, 3))
            .is_err());
    }
    assert_eq!(fs::read(tmp.path().join("seed")).unwrap(), b"original");
}

#[cfg(unix)]
#[test]
fn overwrite_never_truncates_linked_targets() {
    let tmp = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let seed = outside.path().join("seed");
    fs::write(&seed, b"original").unwrap();
    fs::hard_link(&seed, tmp.path().join("hard")).unwrap();
    std::os::unix::fs::symlink(&seed, tmp.path().join("symbolic")).unwrap();
    let mut s = Session::default();
    let rw = s.grant(tmp.path(), Access::ReadWrite).unwrap();
    for name in ["hard", "symbolic"] {
        for d in [D::FILE_SUPERSEDE, D::FILE_OVERWRITE, D::FILE_OVERWRITE_IF] {
            assert!(s.dispatch(create_request(rw, name, d, 0, 3)).is_err());
            assert_eq!(fs::read(&seed).unwrap(), b"original");
        }
    }
}
