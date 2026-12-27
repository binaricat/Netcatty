use super::{SkillFiles, DOCS};
use std::fs;

#[test]
fn persistent_guide_survives_turn_and_matches_all_embedded_docs() {
    let root = tempfile::tempdir().unwrap();
    let path = SkillFiles::guide_path(root.path()).unwrap();
    let dir = path.parent().unwrap();
    let turn = SkillFiles::create().unwrap();
    let ephemeral = turn.path();
    for &(relative, content) in DOCS {
        let doc = dir.join(relative);
        assert_eq!(fs::read(&doc).unwrap(), content);
        assert!(doc.metadata().unwrap().permissions().readonly());
        assert_eq!(
            fs::read(ephemeral.parent().unwrap().join(relative)).unwrap(),
            content
        );
    }
    drop(turn);
    assert!(!ephemeral.exists());
    assert!(path.is_file());
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
    assert_eq!(
        fs::read_dir(dir.join("references")).unwrap().count(),
        DOCS.len() - 1
    );
    assert_eq!(SkillFiles::guide_path(root.path()).unwrap(), path);
}

#[test]
fn concurrent_guide_requests_publish_one_complete_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let gate = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        let writers: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    gate.wait();
                    SkillFiles::guide_path(root.path()).unwrap()
                })
            })
            .collect();
        let paths: Vec<_> = writers.into_iter().map(|w| w.join().unwrap()).collect();
        assert!(paths.iter().all(|path| path == &paths[0]));
    });
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
}

#[test]
fn invalid_or_incomplete_guide_is_never_overwritten() {
    let root = tempfile::tempdir().unwrap();
    let path = SkillFiles::guide_path(root.path()).unwrap();
    let dir = path.parent().unwrap();
    let reference = dir.join("references/exec.md");
    fs::rename(&reference, root.path().join("backup")).unwrap();
    assert!(SkillFiles::guide_path(root.path()).is_err());
    assert!(!reference.exists());
    let bytes = vec![b'x'; root.path().join("backup").metadata().unwrap().len() as usize];
    fs::write(&reference, &bytes).unwrap();
    let mut permissions = reference.metadata().unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&reference, permissions).unwrap();
    assert!(SkillFiles::guide_path(root.path()).is_err());
    assert_eq!(fs::read(reference).unwrap(), bytes);
    fs::rename(dir, root.path().join("saved")).unwrap();
    fs::create_dir(dir).unwrap();
    assert!(SkillFiles::guide_path(root.path()).is_err());
    assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn rejects_linked_profile_guide_references_and_documents() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let profile = root.path().join("profile");
    fs::create_dir(&profile).unwrap();
    let path = SkillFiles::guide_path(&profile).unwrap();
    let dir = path.parent().unwrap();
    let refs = dir.join("references");
    let reference = refs.join("sftp.md");
    let original = root.path().join("original");
    for target in [&profile, &dir.to_path_buf(), &refs, &path, &reference] {
        fs::rename(target, &original).unwrap();
        symlink(&original, target).unwrap();
        assert!(SkillFiles::guide_path(&profile).is_err());
        fs::remove_file(target).unwrap();
        fs::rename(&original, target).unwrap();
    }
    fs::hard_link(&path, &original).unwrap();
    assert!(SkillFiles::guide_path(&profile).is_err());
}
