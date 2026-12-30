use super::*;

#[::core::prelude::v1::test]
fn pending_pause_freezes_only_the_collapsed_preview_until_resume() {
    let mut root = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
    root.status = Status::Pausing;
    root.details.is_directory = true;
    root.transferred_bytes = 7;
    let mut live = vec![];
    for (id, status) in [
        ("next", Status::Queued),
        ("a", Status::Pausing),
        ("b", Status::Active),
        ("c", Status::Active),
    ] {
        let mut child = root.clone();
        child.id = id.into();
        child.status = status;
        child.details.is_directory = false;
        live.push(child);
    }
    let mut children = Children::from([(root.id.clone(), live)]);
    let mut saved = HashMap::new();
    let mut rows = [root.clone()];
    let first = project(&mut saved, &mut rows, &children);
    assert_eq!(
        first[&root.id].iter().map(|t| &*t.id).collect::<Vec<_>>(),
        ["a", "b"]
    );
    children
        .get_mut(&root.id)
        .unwrap()
        .retain(|t| t.status == Status::Queued);
    root.transferred_bytes = 11;
    rows[0] = root.clone();
    let frozen = project(&mut saved, &mut rows, &children);
    assert_eq!(rows[0].transferred_bytes, 7);
    assert_eq!(frozen[&root.id][0].id, "a");
    assert_eq!(children[&root.id][0].id, "next");
    root.status = Status::Active;
    rows[0] = root.clone();
    assert!(project(&mut saved, &mut rows, &children).is_empty());
    assert_eq!(rows[0].transferred_bytes, 11);
    rows[0].status = Status::Pausing;
    assert_eq!(
        project(&mut saved, &mut rows, &children)[&root.id][0].id,
        "next"
    );
}
