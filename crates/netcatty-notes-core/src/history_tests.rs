use super::*;

#[test]
fn small_edits_share_a_large_document_and_restore_all_hundred_revisions() {
    let text = "A".repeat(1_000_000);
    let revision = |i: usize| format!("{}{}{}", &text[..500_000], i, &text[500_000..]);
    let mut history = NoteHistory::default();
    for i in 0..100 {
        history.push(revision(i));
    }
    let bytes = history.latest().unwrap().len()
        + history
            .older
            .iter()
            .map(|edit| edit.removed.len())
            .sum::<usize>();
    println!("Saved text bytes {bytes}");
    assert!(bytes < 1_010_000);
    for i in (0..100).rev() {
        assert_eq!(history.pop().unwrap(), revision(i));
    }
    assert!(history.pop().is_none());
}

#[test]
fn unicode_boundaries_insertions_deletions_and_disjoint_replacements_round_trip() {
    let mut texts = vec![
        "", "中", "文", "😀", "😁", "Ѐ", "一", "e\u{301}", "ab", "abab", "\r\n",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<_>>();
    for c in ["中", "丮", "🥺", "😀"] {
        texts.push(format!("{}{c}{}", "字".repeat(341), "a".repeat(1023)));
    }
    for a in &texts {
        for b in &texts {
            assert_eq!(Edit::between(a, b).restore(b), *a);
        }
    }
}

#[test]
fn history_branches_independently_and_expires_only_the_oldest_revisions() {
    let mut history = NoteHistory::default();
    for i in 0..130 {
        history.push(format!("note {i}"));
    }
    let mut branch = history.clone();
    assert_eq!(branch.pop().as_deref(), Some("note 129"));
    branch.push("new".into());
    assert_eq!(branch.pop().as_deref(), Some("new"));
    assert_eq!(branch.pop().as_deref(), Some("note 128"));
    for i in (30..130).rev() {
        assert_eq!(history.pop().unwrap(), format!("note {i}"));
    }
    assert!(history.pop().is_none());
}
