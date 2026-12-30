use super::*;
use serde_json::json;

fn input(chat: &str, terminal: Option<&str>, body: &str) -> StoreToolOutputInput {
    StoreToolOutputInput {
        chat_session_id: chat.into(),
        session_id: terminal.map(str::to_owned),
        capability_id: "terminal.execute".into(),
        content: RedactedModelOutput::from_tool_result("terminal_execute", body),
        preview_chars: None,
    }
}

fn request(handle: &ToolOutputHandle, mode: ToolOutputReadMode) -> ReadToolOutputInput {
    ReadToolOutputInput {
        handle_id: handle.id.clone(),
        mode,
        max_chars: None,
        offset: None,
        query: None,
    }
}

#[test]
fn only_redacted_model_copy_reaches_preview_storage_and_slices() {
    let store = ToolOutputStore::new();
    let raw = r#"{"password":"example-fixture","stdout":"Bearer abcdefghijklmnop"}"#;
    let handle = store.store(input("owner", None, raw)).unwrap();
    assert_eq!(
        handle.preview,
        r#"{"password":"[REDACTED]","stdout":"Bearer [REDACTED]"}"#
    );
    assert_eq!(text(&store.inner.lock().lru[0].content), handle.preview);
    let wire = serde_json::to_value(&handle).unwrap();
    for key in [
        "fullContent",
        "filePath",
        "full_content",
        "file_path",
        "content",
        "preview",
    ] {
        assert!(wire.get(key).is_none());
    }
    let mut read = request(&handle, ToolOutputReadMode::Range);
    read.max_chars = Some(4);
    let mut pages = String::new();
    loop {
        let page = store.read_chunk("owner", &read).unwrap();
        pages.push_str(&page.content);
        if !page.has_more {
            break;
        }
        read.offset = Some(page.next_offset);
    }
    assert_eq!(pages, handle.preview);
    read.mode = ToolOutputReadMode::Search;
    read.offset = None;
    read.query = Some("example-fixture".into());
    assert_eq!(
        store.read_chunk("owner", &read).unwrap().match_offsets,
        Some(vec![])
    );
}

#[test]
fn masking_precedes_retention_even_when_the_marker_would_split_a_secret() {
    let mut store = ToolOutputStore::new();
    store.max_handle_chars = 100;
    let output = format!("Bearer {} done", "mock".repeat(100));
    let h = store.store(input("chat", None, &output)).unwrap();
    assert_eq!(h.preview, "Bearer [REDACTED] done");
    assert_eq!(h.total_chars, h.preview.len());
    assert!(!h.source_truncated);
    assert_eq!(text(&store.inner.lock().lru[0].content), h.preview);
}

#[test]
fn caller_supplies_chat_and_no_cross_chat_fallback_exists() {
    let store = ToolOutputStore::new();
    assert!(store.store(input("  ", None, "x")).is_none());
    let h = store
        .store(input("owner", Some("terminal"), "owner only"))
        .unwrap();
    assert!(h.id.starts_with("tool-output-"));
    assert!(
        serde_json::from_value::<ReadToolOutputInput>(
            json!({"handleId":h.id,"chatSessionId":"owner"})
        )
        .is_err()
    );
    let read: ReadToolOutputInput = serde_json::from_value(json!({"handleId":h.id})).unwrap();
    assert_eq!(read.mode, ToolOutputReadMode::Head);
    for chat in ["", "other", "owner "] {
        assert!(store.get(chat, &h.id).is_none());
        assert!(store.list_pending_handles(chat).is_empty());
        assert!(store.read_chunk(chat, &read).is_none());
    }
    assert_eq!(
        store.read_chunk("owner", &read).unwrap().content,
        "owner only"
    );
    assert!(ToolOutputStore::new().read_chunk("owner", &read).is_none());
}

#[test]
fn prune_invalidates_only_owned_results_and_blocks_late_writes_after_churn() {
    let store = ToolOutputStore::new();
    let a = store.store(input("a", Some("shared"), "a")).unwrap();
    let b = store.store(input("b", Some("shared"), "b")).unwrap();
    let c = store.store(input("b", Some("other"), "c")).unwrap();
    store.prune_terminal_session("a", "shared");
    assert!(store.get("a", &a.id).is_none());
    assert!(store.store(input("a", Some("shared"), "late")).is_none());
    assert!(store.get("b", &b.id).is_some());
    store.prune_terminal_session_everywhere("shared");
    assert!(store.get("b", &b.id).is_none());
    assert!(store.get("b", &c.id).is_some());
    store.prune_session("b");
    assert!(store.get("b", &c.id).is_none());
    for i in 0..2048 {
        store.prune_session(&format!("gone-{i}"));
        store.prune_terminal_session_everywhere(&format!("term-{i}"));
    }
    assert!(store.store(input("b", None, "late")).is_none());
    assert!(store.store(input("c", Some("shared"), "late")).is_none());
    assert!(
        store
            .store(input("a", Some("other"), "still open"))
            .is_some()
    );
}

#[test]
fn idle_ttl_refreshes_on_owner_reads_but_not_listing_or_foreign_access() {
    let mut store = ToolOutputStore::new();
    store.now = || 100;
    let a = store.store(input("chat", None, "first")).unwrap();
    let b = store.store(input("chat", None, "second")).unwrap();
    store.now = || 100 + TOOL_OUTPUT_TTL_MS - 1;
    assert!(
        store
            .read_chunk("chat", &request(&b, ToolOutputReadMode::Head))
            .is_some()
    );
    assert!(store.get("other", &a.id).is_none());
    assert_eq!(store.list_pending_handles("chat").len(), 2);
    store.now = || 100 + TOOL_OUTPUT_TTL_MS;
    let entries = store.list_pending_handles("chat");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, b.id);
    store.now = || 100 + 2 * TOOL_OUTPUT_TTL_MS;
    assert!(store.get("chat", &b.id).is_none());
    assert!(store.inner.lock().lru.is_empty());
}

#[test]
fn lru_applies_count_and_utf16_quotas_across_chats_even_in_one_millisecond() {
    let mut store = ToolOutputStore::new();
    store.now = || 100;
    store.max_handles_per_session = 2;
    store.max_handles_global = 3;
    store.max_chars_per_session = 4;
    store.max_chars_global = 6;
    let a = store.store(input("a", None, "a")).unwrap();
    let b = store.store(input("a", None, "b")).unwrap();
    assert!(store.get("a", &a.id).is_some());
    store.store(input("a", None, "c")).unwrap();
    assert!(store.get("a", &b.id).is_none());
    let d = store.store(input("b", None, "d")).unwrap();
    store.store(input("c", None, "e")).unwrap();
    assert!(store.get("a", &a.id).is_none());
    store.store(input("c", None, "😀😀")).unwrap();
    assert_eq!(store.list_pending_handles("c").len(), 1);
    assert_eq!(store.list_pending_handles("b")[0].id, d.id);
    store.store(input("b", None, "💡")).unwrap();
    assert!(store.get("b", &d.id).is_none());
    assert_eq!(store.list_pending_handles("c").len(), 1);
}

#[test]
fn retention_marker_and_preview_fit_the_handle_budget() {
    let mut store = ToolOutputStore::new();
    store.max_handle_chars = 100;
    let mut data = input("chat", None, &format!("a😀{}END", "x".repeat(150)));
    data.preview_chars = Some(2);
    let h = store.store(data).unwrap();
    assert_eq!(h.preview, "a");
    assert_eq!(h.total_chars, 156);
    assert_eq!(h.stored_chars, 100);
    assert!(h.source_truncated);
    let result = store
        .read_chunk("chat", &request(&h, ToolOutputReadMode::Full))
        .unwrap();
    assert!(result.content.starts_with("a😀"));
    assert!(result.content.contains("56 chars omitted"));
    assert!(result.content.ends_with("END"));
    store.max_handle_chars = 2;
    let short = store.store(input("chat", None, "a😀")).unwrap();
    assert_eq!(short.stored_chars, 1);
    assert_eq!(short.preview, "a");
}

#[test]
fn head_tail_full_and_range_obey_utf16_offsets_and_wire_shape() {
    let store = ToolOutputStore::new();
    let h = store.store(input("a", None, "a😀中文")).unwrap();
    let mut read = request(&h, ToolOutputReadMode::Head);
    read.max_chars = Some(2);
    read.offset = Some(2);
    let first = store.read_chunk("a", &read).unwrap();
    assert_eq!(
        serde_json::to_value(first).unwrap(),
        json!({
            "handleId": h.id, "mode":"head","content":"a","totalChars":5,"storedChars":5,
            "sourceTruncated":false,"startOffset":0,"endOffset":1,"nextOffset":1,"hasMore":true
        })
    );
    read.mode = ToolOutputReadMode::Full;
    assert_eq!(store.read_chunk("a", &read).unwrap().content, "a");
    read.mode = ToolOutputReadMode::Range;
    let mid = store.read_chunk("a", &read).unwrap();
    assert_eq!(
        (mid.start_offset, mid.content.as_str(), mid.end_offset),
        (1, "😀", 3)
    );
    read.offset = Some(usize::MAX);
    assert_eq!(store.read_chunk("a", &read).unwrap().content, "");
    read.mode = ToolOutputReadMode::Tail;
    let tail = store.read_chunk("a", &read).unwrap();
    assert_eq!(tail.content, "中文");
    assert!(!tail.has_more);
    read.max_chars = Some(3);
    assert_eq!(store.read_chunk("a", &read).unwrap().content, "中文");
    read.max_chars = Some(0);
    assert_eq!(store.read_chunk("a", &read).unwrap().content, "文");
}

#[test]
fn protocol_numbers_are_floored_and_negative_offsets_start_at_zero() {
    let store = ToolOutputStore::new();
    let h = store.store(input("chat", None, "abcd")).unwrap();
    let read: ReadToolOutputInput = serde_json::from_value(json!({
        "handleId": h.id, "mode":"range", "maxChars":2.99, "offset":-1
    }))
    .unwrap();
    assert_eq!(store.read_chunk("chat", &read).unwrap().content, "ab");
}

#[test]
fn hard_cap_paginates_without_splitting_an_astral_character() {
    let store = ToolOutputStore::new();
    let body = format!("{}😀中文结尾", "a".repeat(11999));
    let h = store.store(input("chat", None, &body)).unwrap();
    let mut read = request(&h, ToolOutputReadMode::Range);
    read.max_chars = Some(usize::MAX);
    let page = store.read_chunk("chat", &read).unwrap();
    assert_eq!(page.next_offset, 11999);
    assert!(page.has_more);
    read.offset = Some(page.next_offset);
    assert_eq!(
        page.content + &store.read_chunk("chat", &read).unwrap().content,
        body
    );
}

#[test]
fn search_counts_original_units_and_includes_only_rendered_matches() {
    let store = ToolOutputStore::new();
    let h = store.store(input("chat", None, "İ😀中FaIL fail")).unwrap();
    let mut read = request(&h, ToolOutputReadMode::Search);
    read.query = Some("FAIL".into());
    read.max_chars = Some(1);
    let first = store.read_chunk("chat", &read).unwrap();
    assert_eq!(first.content, "[");
    assert_eq!(first.match_offsets, Some(vec![4]));
    assert_eq!(first.next_offset, 8);
    assert!(first.has_more);
    read.offset = Some(first.next_offset);
    read.max_chars = None;
    let second = store.read_chunk("chat", &read).unwrap();
    assert_eq!(second.match_offsets, Some(vec![9]));
    assert_eq!(second.content, "[match offset=9]\nİ😀中FaIL fail");
    assert!(!second.has_more);
    read.query = Some("i".into());
    read.offset = None;
    let folded = store.read_chunk("chat", &read).unwrap();
    assert_eq!(folded.match_offsets, Some(vec![0, 6, 11]));
    assert_eq!(folded.next_offset, 12);
}

#[test]
fn search_caps_match_count_accounts_for_separators_and_preserves_query_spaces() {
    let store = ToolOutputStore::new();
    let h = store.store(input("chat", None, &"a".repeat(21))).unwrap();
    let mut read = request(&h, ToolOutputReadMode::Search);
    read.query = Some("A".into());
    let page = store.read_chunk("chat", &read).unwrap();
    assert_eq!(page.match_offsets.unwrap().len(), 20);
    assert_eq!(page.next_offset, 20);
    assert!(page.has_more);
    read.max_chars = Some(2 * ("[match offset=0]\n".len() + 21) + 1);
    assert_eq!(
        store.read_chunk("chat", &read).unwrap().match_offsets,
        Some(vec![0])
    );
    read.query = Some(" a ".into());
    assert_eq!(
        store.read_chunk("chat", &read).unwrap().content,
        "No matches found."
    );
    read.query = None;
    assert_eq!(
        store.read_chunk("chat", &read).unwrap().content,
        "Search query is required."
    );
}

#[test]
fn search_budget_stops_before_surrogate_and_resumes_from_an_arbitrary_offset() {
    let store = ToolOutputStore::new();
    let h = store.store(input("chat", None, "ABC😁zB")).unwrap();
    let mut read = request(&h, ToolOutputReadMode::Search);
    read.query = Some("b".into());
    read.max_chars = Some(21);
    let first = store.read_chunk("chat", &read).unwrap();
    assert_eq!(first.content, "[match offset=1]\nABC");
    assert_eq!(first.next_offset, 2);
    assert!(first.has_more);
    let h = store.store(input("chat", None, "aaa")).unwrap();
    read.handle_id = h.id;
    read.offset = Some(1);
    read.query = Some("aa".into());
    let next = store.read_chunk("chat", &read).unwrap();
    assert_eq!(next.match_offsets, Some(vec![1]));
    assert!(!next.has_more);
}

#[test]
fn tool_output_store_supports_head_tail_range_search_and_terminal_pruning() {
    let store = ToolOutputStore::new();
    let content = format!(
        "{}ERROR: disk full on /var{}",
        "a".repeat(200),
        "b".repeat(200)
    );
    let handle = store
        .store(StoreToolOutputInput {
            chat_session_id: "chat-1".into(),
            capability_id: "terminal.execute".into(),
            content: RedactedModelOutput::from_tool_result("terminal_execute", &content),
            session_id: Some("term-1".into()),
            preview_chars: Some(40),
        })
        .unwrap();

    let head = store
        .read_chunk(
            "chat-1",
            &ReadToolOutputInput {
                handle_id: handle.id.clone(),
                mode: ToolOutputReadMode::Head,
                max_chars: Some(50),
                offset: None,
                query: None,
            },
        )
        .unwrap();
    assert_eq!(head.content.len(), 50);
    assert!(head.has_more);

    let search = store
        .read_chunk(
            "chat-1",
            &ReadToolOutputInput {
                handle_id: handle.id.clone(),
                mode: ToolOutputReadMode::Search,
                max_chars: Some(1000),
                offset: None,
                query: Some("disk full".into()),
            },
        )
        .unwrap();
    assert!(search.content.contains("ERROR: disk full"));
    assert_eq!(search.match_offsets.as_deref(), Some(&[207][..]));

    store.prune_terminal_session_everywhere("term-1");
    assert!(store.get("chat-1", &handle.id).is_none());
}

#[test]
fn tiny_emoji_pages_stop_instead_of_repeating_the_same_offset() {
    let store = ToolOutputStore::new();
    let h = store.store(input("a", None, "😀")).unwrap();
    for mode in [ToolOutputReadMode::Head, ToolOutputReadMode::Tail, ToolOutputReadMode::Range] {
        let mut read = request(&h, mode);
        read.max_chars = Some(1);
        let page = store.read_chunk("a", &read).unwrap();
        assert_eq!(page.content, "");
        assert!(!page.has_more);
        assert!(page.error.unwrap().contains("Do not repeat"));
        read.max_chars = Some(2);
        assert_eq!(store.read_chunk("a", &read).unwrap().content, "😀");
    }
    let mut read = request(&h, ToolOutputReadMode::Search);
    read.max_chars = Some(3);
    read.query = Some("x".repeat(10_000));
    assert_eq!(store.read_chunk("a", &read).unwrap().content, "No ");
}

#[test]
fn terminal_denials_survive_sparse_to_dense_transition() {
    let mut denied = LifecycleDenySet {
        seed: RandomState::new(),
        bits: DenyBits::Sparse(Default::default()),
    };
    denied.add(Some("chat"), None);
    denied.add(Some("chat"), Some("pty"));
    for i in 0..100 {
        denied.add(None, Some(&i.to_string()));
    }
    assert!(matches!(denied.bits, DenyBits::Sparse(_)));
    for i in 100..SPARSE_LIMIT {
        denied.add(None, Some(&i.to_string()));
    }
    assert!(matches!(denied.bits, DenyBits::Dense(_)));
    assert!(denied.contains(Some("chat"), None));
    assert!(denied.contains(Some("chat"), Some("pty")));
    for i in 0..SPARSE_LIMIT {
        assert!(denied.contains(None, Some(&i.to_string())));
    }
}


#[test]
fn unavailable_large_user_input_handle_does_not_omit_instructions() {
    let store = ToolOutputStore::new();
    let paste = format!("{}\nCRITICAL_INSTRUCTION_KEEP_READ_ONLY\n{}", "H".repeat(15_000), "T".repeat(15_000));
    store.prune_session("closed");
    assert!(store.fit_large_user_input_for_budget("closed",&paste,|text|text.len()<480).is_none());
    let fitted = store.fit_large_user_input_for_model("closed", &paste);
    assert!(store.list_pending_handles("closed").is_empty());
    assert!(fitted.contains("CRITICAL_INSTRUCTION_KEEP_READ_ONLY"), "input shortened without recoverable handle: {} -> {} chars",paste.len(),fitted.len());
    assert_eq!(fitted.len(),paste.len());
}

#[test]
fn oversized_large_user_input_never_claims_partial_handle_is_complete_or_evicts_old_output() {
    let mut store = ToolOutputStore::new();
    store.max_handle_chars = 25_000;
    store.max_chars_per_session = 25_000;
    let old = store.store(input("owner",None,"previous recoverable output")).unwrap();
    let paste = format!("{}\nCRITICAL_INSTRUCTION_KEEP_READ_ONLY\n{}", "H".repeat(15_000), "T".repeat(15_000));
    assert!(store.fit_large_user_input_for_budget("owner",&paste,|text|text.len()<480).is_none());
    assert_eq!(store.fit_large_user_input_for_model("owner",&paste).len(),paste.len());
    assert!(store.get("owner",&old.id).is_some());
    assert_eq!(store.list_pending_handles("owner").len(),1);
}

#[test]
fn budgeted_large_user_input_uses_only_complete_recoverable_handles() {
    let store = ToolOutputStore::new();
    let paste = format!("{}\nCRITICAL_INSTRUCTION_KEEP_READ_ONLY\n{}", "H".repeat(6000), "T".repeat(6000));
    let fitted = store.fit_large_user_input_for_budget("owner", &paste, |value| value.len() <= 480).unwrap();
    assert!(fitted.len() <= 480 && fitted.contains("tool_output_read"));
    let handle=store.list_pending_handles("owner").remove(0);
    assert_eq!(handle.stored_chars,paste.encode_utf16().count());
    assert!(!handle.source_truncated);
    let mut read=request(&handle,ToolOutputReadMode::Search);
    read.query=Some("CRITICAL_INSTRUCTION_KEEP_READ_ONLY".into());
    assert!(store.read_chunk("owner",&read).unwrap().content.contains("CRITICAL_INSTRUCTION_KEEP_READ_ONLY"));
    store.prune_session("closed");
    assert_eq!(store.fit_large_user_input_for_budget("closed",&paste,|value|value.len()<=480),None);
    assert_eq!(store.fit_large_user_input_for_budget("closed",&paste,|value|value.len()<=20_000).as_deref(),Some(paste.as_str()));
}

#[test]
fn impossible_large_user_input_preview_or_utf16_quota_leaves_other_handles_intact() {
    let mut store=ToolOutputStore::new();
    store.max_handle_chars=40_000;
    let old=store.store(input("owner",None,"existing output")).unwrap();
    let paste="😀".repeat(26_000);
    assert!(store.fit_large_user_input_for_budget("owner",&paste,|value|value.len()<=450).is_none());
    let possible="A".repeat(26_000);
    assert!(store.fit_large_user_input_for_budget("owner",&possible,|value|value.len()<=20).is_none());
    assert!(store.get("owner",&old.id).is_some());
    assert_eq!(store.list_pending_handles("owner").len(),1);
}
