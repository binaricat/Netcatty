use super::{
    MarkdownAction, NoteEditorMode, NotesAction, NotesState, clamp_notes_tree_width,
    wrap_markdown_syntax,
};

#[test]
fn notes_default_has_zero_demo_fixtures() {
    let state = NotesState::default();
    assert!(state.notes.is_empty());
    assert!(state.groups.is_empty());
    assert!(state.selected_note_id.is_empty());
    assert!(state.expanded_groups.is_empty());
}

#[test]
fn notes_clamp_tree_width_and_popover_toggle_dismiss() {
    assert_eq!(clamp_notes_tree_width(100.0), 160.0);
    assert_eq!(clamp_notes_tree_width(300.0), 300.0);
    assert_eq!(clamp_notes_tree_width(900.0), 520.0);

    let mut state = NotesState::default();
    state.apply(NotesAction::ToggleModeMenu);
    assert!(state.mode_menu_open);
    state.apply(NotesAction::ToggleModeMenu);
    assert!(!state.mode_menu_open);

    state.apply(NotesAction::ToggleHeadingMenu);
    assert!(state.heading_menu_open);
    state.apply(NotesAction::ClosePopovers);
    assert!(!state.heading_menu_open);
    assert!(!state.mode_menu_open);
    assert!(!state.export_menu_open);
    assert!(!state.typography_menu_open);
    assert!(state.row_menu_note_id.is_none());
}

#[test]
fn notes_pin_create_and_host_connect() {
    let mut state = NotesState::default();
    state.apply(NotesAction::SetEditorMode(NoteEditorMode::Reading));
    state.apply(NotesAction::CreateNote);
    assert_eq!(state.notes.len(), 1);
    assert_eq!(state.editor_mode, NoteEditorMode::Reading);
    let note = &state.notes[0];
    assert_eq!(uuid::Uuid::parse_str(&note.id).unwrap().get_version_num(), 4);
    assert!(note.title.is_empty() && note.markdown.is_empty() && note.tags.is_empty());
    let connect = state.apply(NotesAction::ConnectLinkedHost("host-1".into()));
    assert_eq!(connect.as_deref(), Some("host-1"));
}

#[test]
fn notes_preview_sizes_reload_and_reset_independently() {
    let mut state = NotesState::default();
    state.set_font_sizes(Some(16.0), Some(18.0));
    assert_eq!((state.editor_font_size_px, state.code_font_size_px), (16.0, 18.0));
    state.apply(NotesAction::SetEditorFontSize(14.0));
    assert_eq!((state.editor_font_size_px, state.code_font_size_px), (14.0, 18.0));
    state.set_font_sizes(Some(16.0), None);
    assert_eq!((state.editor_font_size_px, state.code_font_size_px), (16.0, 13.0));
    state.set_font_sizes(None, None);
    assert_eq!((state.editor_font_size_px, state.code_font_size_px), (14.0, 13.0));
}

#[test]
fn note_source_rows_use_the_code_size_independently_of_body_size() {
    let mut state = NotesState::default();
    state.apply(NotesAction::SetEditorFontSize(16.0));
    assert_eq!(state.code_font_size_px, 13.0);
    state.apply(NotesAction::SetCodeFontSize(18.0));
    state.apply(NotesAction::SetEditorMode(NoteEditorMode::Source));
    state.apply(NotesAction::TogglePreviewMode);
    assert_eq!(state.code_font_size_px, 18.0);
    assert_eq!(state.editor_font_size_px, 16.0);
    state.set_code_font_size(Some(26.0));
    assert_eq!(state.code_font_size_px, 26.0);
    state.set_code_font_size(None);
    assert_eq!(state.code_font_size_px, 13.0);
}

#[test]
fn notes_mode_switching_keeps_preview_mode_synced() {
    let mut state = NotesState::default();
    assert!(state.preview_mode);
    assert_eq!(state.editor_mode, NoteEditorMode::LivePreview);

    state.apply(NotesAction::SetEditorMode(NoteEditorMode::Source));
    assert!(!state.preview_mode);
    assert_eq!(state.editor_mode, NoteEditorMode::Source);

    state.apply(NotesAction::TogglePreviewMode);
    assert!(state.preview_mode);
    assert_eq!(state.editor_mode, NoteEditorMode::LivePreview);
}

#[test]
fn notes_live_edit_title_markdown_custom_tag_and_custom_folder() {
    let mut state = NotesState::default();
    state.apply(NotesAction::CreateNote);
    let note_id = state.notes[0].id.clone();

    state.apply(NotesAction::UpdateNoteTitle(
        note_id.clone(),
        "Updated Runbook".into(),
    ));
    state.apply(NotesAction::UpdateNoteMarkdown(
        note_id.clone(),
        "# Updated\n\nNew content".into(),
    ));
    state.apply(NotesAction::AddTag(note_id.clone(), "#oncall".into()));
    state.apply(NotesAction::CreateGroupWithName("SRE Playbooks".into()));

    let note = state.notes.iter().find(|n| n.id == note_id).unwrap();
    assert_eq!(note.title, "Updated Runbook");
    assert_eq!(note.markdown, "# Updated\n\nNew content");
    assert!(note.tags.iter().any(|t| t == "#oncall"));
    assert!(state.groups.iter().any(|g| g == "SRE Playbooks"));
}

#[test]
fn wrap_markdown_syntax_preserves_newlines_and_formats_all_toolbar_actions() {
    let bold = wrap_markdown_syntax("hello world", 6, 11, MarkdownAction::Bold);
    assert_eq!(bold.text, "hello **world**");
    assert_eq!((bold.selection_start, bold.selection_end), (8, 13));

    let underline = wrap_markdown_syntax("abc", 0, 3, MarkdownAction::Underline);
    assert_eq!(underline.text, "<u>abc</u>");

    let table = wrap_markdown_syntax("# Doc", 5, 5, MarkdownAction::Table);
    assert!(table.text.contains("| Column 1 | Column 2 | Column 3 |"));
    assert!(table.text.contains('\n'));

    let math = wrap_markdown_syntax("x", 0, 1, MarkdownAction::Math);
    assert_eq!(math.text, "\n```latex\nx\n```\n");

    let tasks = wrap_markdown_syntax("one\ntwo", 0, 7, MarkdownAction::Task);
    assert_eq!(tasks.text, "\n- [ ] one\n- [ ] two\n");

    let quote = wrap_markdown_syntax("line1\nline2", 0, 11, MarkdownAction::Quote);
    assert_eq!(quote.text, "\n> line1\n> line2\n");

    let link = wrap_markdown_syntax("docs", 0, 4, MarkdownAction::Link);
    assert_eq!(link.text, "[docs](https://)");

    let img = wrap_markdown_syntax("arch", 0, 4, MarkdownAction::Image);
    assert_eq!(img.text, "![arch](https://)");
}

#[test]
fn notes_toolbar_apply_undo_redo_and_typography_font_size() {
    let mut state = NotesState::default();
    state.apply(NotesAction::CreateNote);
    let note_id = state.notes[0].id.clone();
    let original = state.notes[0].markdown.clone();
    state.apply(NotesAction::ApplyMarkdownAction {
        note_id: note_id.clone(),
        action: MarkdownAction::Table,
        selection: None,
    });
    assert!(state.notes[0].markdown.contains("| Column 1 |"));

    state.apply(NotesAction::ApplyMarkdownAction {
        note_id: note_id.clone(),
        action: MarkdownAction::Undo,
        selection: None,
    });
    assert_eq!(state.notes[0].markdown, original);

    state.apply(NotesAction::ApplyMarkdownAction {
        note_id,
        action: MarkdownAction::Redo,
        selection: None,
    });
    assert!(state.notes[0].markdown.contains("| Column 1 |"));

    state.apply(NotesAction::SetEditorFontSize(18.0));
    assert_eq!(state.editor_font_size_px, 18.0);
    state.apply(NotesAction::SetEditorFontSize(99.0));
    assert_eq!(state.editor_font_size_px, 20.0);
}

#[test]
fn notes_empty_folder_selection_creates_note_inside_folder() {
    let mut state = NotesState::default();
    state.groups = vec!["EmptyFolder".into(), "Ops/Sub".into()];
    state.notes.push(super::VaultNoteItem {
        id: "root-1".into(),
        title: "Root Note".into(),
        group: String::new(),
        tags: vec![],
        pinned: false,
        linked_host_ids: vec![],
        markdown: String::new(),
        updated_label: "Just now".into(),
        reordered_at: None,
    });
    state.selected_note_id = "root-1".into();

    // Clicking an empty folder selects that folder and clears note selection.
    state.apply(NotesAction::ToggleGroupExpanded("EmptyFolder".into()));
    assert!(state.selected_note_id.is_empty());
    assert_eq!(state.selected_group.as_deref(), Some("EmptyFolder"));

    // Creating a note places it inside the selected empty folder.
    state.apply(NotesAction::CreateNote);
    assert_eq!(state.notes.len(), 2);
    let created = state.notes.last().unwrap();
    assert_eq!(created.group, "EmptyFolder");
    assert_eq!(state.selected_note_id, created.id);
    assert!(state.selected_group.is_none());
    assert!(state.expanded_groups.contains("EmptyFolder"));

    // Creating directly via CreateNoteInGroup expands ancestors too.
    state.apply(NotesAction::CreateNoteInGroup("Ops/Sub".into()));
    let nested = state.notes.last().unwrap();
    assert_eq!(nested.group, "Ops/Sub");
    assert!(state.expanded_groups.contains("Ops"));
    assert!(state.expanded_groups.contains("Ops/Sub"));
}

#[test]
fn notes_group_subfolder_creation_and_rename_cascade_subtree() {
    let mut state = NotesState::default();
    state.groups = vec![
        "Ops".into(),
        "Ops/Runbooks".into(),
        "Ops/Empty".into(),
        "OpsBackup".into(),
    ];
    state.expanded_groups.insert("Ops".into());
    state.expanded_groups.insert("Ops/Runbooks".into());
    state.notes = vec![
        super::VaultNoteItem {
            id: "n-ops".into(),
            title: "Ops Note".into(),
            group: "Ops".into(),
            tags: vec![],
            pinned: false,
            linked_host_ids: vec![],
            markdown: String::new(),
            updated_label: "1m ago".into(),
            reordered_at: None,
        },
        super::VaultNoteItem {
            id: "n-sub".into(),
            title: "Runbook".into(),
            group: "Ops/Runbooks".into(),
            tags: vec![],
            pinned: false,
            linked_host_ids: vec![],
            markdown: String::new(),
            updated_label: "1m ago".into(),
            reordered_at: None,
        },
        super::VaultNoteItem {
            id: "n-other".into(),
            title: "Backup".into(),
            group: "OpsBackup".into(),
            tags: vec![],
            pinned: false,
            linked_host_ids: vec![],
            markdown: String::new(),
            updated_label: "1m ago".into(),
            reordered_at: None,
        },
    ];

    // Subfolder creation from context menu.
    state.apply(NotesAction::BeginNewSubfolder(Some("Ops".into())));
    assert!(state.new_folder_open);
    assert_eq!(
        state.creating_group_parent,
        Some(Some("Ops".to_string()))
    );
    state.apply(NotesAction::CreateGroupWithNameIn {
        parent: Some("Ops".into()),
        name: "Checklists".into(),
    });
    assert!(!state.new_folder_open);
    assert!(state.groups.iter().any(|g| g == "Ops/Checklists"));
    assert_eq!(state.selected_group.as_deref(), Some("Ops/Checklists"));

    // Inline rename start/cancel leaves state intact.
    state.apply(NotesAction::BeginRenameGroup("Ops".into()));
    assert_eq!(state.editing_group_path.as_deref(), Some("Ops"));
    state.apply(NotesAction::CancelRenameGroup);
    assert!(state.editing_group_path.is_none());

    // Rename cascades across groups, nested notes, expanded_groups, and selected_group.
    state.apply(NotesAction::RenameGroup {
        old_path: "Ops".into(),
        new_name: "Infra".into(),
    });
    assert_eq!(
        state.groups,
        vec![
            "Infra",
            "Infra/Runbooks",
            "Infra/Empty",
            "OpsBackup",
            "Infra/Checklists",
        ]
    );
    assert_eq!(
        state.notes.iter().find(|n| n.id == "n-ops").unwrap().group,
        "Infra"
    );
    assert_eq!(
        state.notes.iter().find(|n| n.id == "n-sub").unwrap().group,
        "Infra/Runbooks"
    );
    assert_eq!(
        state.notes.iter().find(|n| n.id == "n-other").unwrap().group,
        "OpsBackup"
    );
    assert_eq!(state.selected_group.as_deref(), Some("Infra/Checklists"));
    assert!(state.expanded_groups.contains("Infra"));
    assert!(state.expanded_groups.contains("Infra/Runbooks"));
    assert!(!state.expanded_groups.contains("Ops"));

    // Blank rename is a safe no-op.
    state.apply(NotesAction::RenameGroup {
        old_path: "Infra".into(),
        new_name: "   ".into(),
    });
    assert!(state.groups.iter().any(|g| g == "Infra"));
}

#[test]
fn notes_outline_heading_extraction_and_active_heading_tracking() {
    let md = "\
# **Prod** [Bastion](ssh://10.0.0.5)
```bash
# not a heading
```
## Details
Text
## Details
";
    let headings = super::extract_note_headings(md);
    assert_eq!(headings.len(), 3);
    assert_eq!(headings[0].level, 1);
    assert_eq!(headings[0].text, "Prod Bastion");
    assert_eq!(headings[0].line, 1);
    assert_eq!(headings[1].level, 2);
    assert_eq!(headings[1].text, "Details");
    assert_eq!(headings[1].line, 5);
    assert_eq!(headings[2].level, 2);
    assert_eq!(headings[2].text, "Details");
    assert_eq!(headings[2].line, 7);
    assert_ne!(headings[1].id, headings[2].id);

    let mut state = NotesState::default();
    state.apply(NotesAction::CreateNote);
    let nid = state.notes[0].id.clone();
    state.apply(NotesAction::UpdateNoteMarkdown(nid.clone(), md.into()));
    state.apply(NotesAction::ToggleOutline);
    assert!(state.show_outline);

    state.apply(NotesAction::SelectOutlineHeading {
        id: headings[2].id.clone(),
        level: headings[2].level,
        text: headings[2].text.clone(),
        line: headings[2].line,
        occurrence: 1,
    });
    assert_eq!(
        state.active_heading_id.as_deref(),
        Some(headings[2].id.as_str())
    );

    // Editing content clears active heading highlight (matches Electron NoteOutline).
    state.apply(NotesAction::UpdateNoteMarkdown(nid, "# New".into()));
    assert!(state.active_heading_id.is_none());
}

#[test]
fn notes_inline_host_picker_and_link_resolution_parity() {
    assert_eq!(
        super::get_host_picker_trigger_range("@"),
        Some(super::HostPickerTrigger {
            query: String::new(),
            start_offset: 0,
            trigger: '@',
        })
    );
    assert_eq!(
        super::get_host_picker_trigger_range("Connect via /prod-1"),
        Some(super::HostPickerTrigger {
            query: "prod-1".into(),
            start_offset: 12,
            trigger: '/',
        })
    );
    assert_eq!(super::get_host_picker_trigger_range("user@example.com"), None);
    assert_eq!(super::get_host_picker_trigger_range("Connect via @prod "), None);

    let hosts = vec![
        super::NoteHostCandidate {
            id: "h1".into(),
            label: "Prod Bastion".into(),
            hostname: "10.2.0.32".into(),
            username: "ops".into(),
            port: 2222,
            protocol: "ssh".into(),
            tags: vec!["gateway".into()],
        },
        super::NoteHostCandidate {
            id: "h2".into(),
            label: "Win Box".into(),
            hostname: "10.2.0.99".into(),
            username: "admin".into(),
            port: 3389,
            protocol: "rdp".into(),
            tags: vec![],
        },
        super::NoteHostCandidate {
            id: "h3".into(),
            label: "Edge IPv6".into(),
            hostname: "2001:db8::1".into(),
            username: "root user".into(),
            port: 22,
            protocol: "ssh".into(),
            tags: vec!["ipv6".into()],
        },
    ];

    let filtered = super::filter_host_picker_hosts(&hosts, "gateway");
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].id, "h1");
    assert_eq!(
        super::format_ssh_deep_link_for_host(&hosts[0]),
        "ssh://ops@10.2.0.32:2222"
    );
    assert_eq!(
        super::format_ssh_deep_link_for_host(&hosts[2]),
        "ssh://root%20user@[2001:db8::1]"
    );
    assert!(super::should_handle_host_picker_navigation_key(true, "enter", 1));
    assert!(super::should_handle_host_picker_navigation_key(true, "escape", 0));
    assert!(!super::should_handle_host_picker_navigation_key(true, "enter", 0));

    assert_eq!(
        super::classify_note_link_action(&hosts, "ssh://ops@10.2.0.32:2222", Some("Prod Bastion")),
        Some(super::NoteLinkTarget::Host(
            super::NoteHostLinkOpenTarget::SavedHost {
                host_id: "h1".into(),
                label: "Prod Bastion".into(),
            }
        ))
    );
    assert_eq!(
        super::classify_note_link_action(&hosts, "10.2.0.32:2222", Some("Prod Bastion")),
        Some(super::NoteLinkTarget::Host(
            super::NoteHostLinkOpenTarget::SavedHost {
                host_id: "h1".into(),
                label: "Prod Bastion".into(),
            }
        ))
    );
    assert_eq!(
        super::classify_note_link_action(&hosts, "ssh://deploy@unknown.example:2200", Some("unknown")),
        Some(super::NoteLinkTarget::Host(
            super::NoteHostLinkOpenTarget::DraftSsh {
                label: "deploy@unknown.example".into(),
                hostname: "unknown.example".into(),
                username: "deploy".into(),
                port: 2200,
            }
        ))
    );
    assert_eq!(
        super::classify_note_link_action(&hosts, "https://netcatty.app/docs", Some("Docs")),
        Some(super::NoteLinkTarget::ExternalUrl(
            "https://netcatty.app/docs".into()
        ))
    );
    for non_link in [
        "/docs",
        "#section",
        "./docs",
        "../docs",
        "docs/page",
        "about:blank",
        "file:///etc/passwd",
    ] {
        assert_eq!(
            super::classify_note_link_action(&hosts, non_link, Some("Prod Bastion")),
            None,
            "expected `{non_link}` to not resolve as a note host/external link"
        );
    }
}

#[test]
fn notes_share_only_unchanged_host_lists() {
    let state = NotesState::default();
    let mut hosts = [crate::runtime::vault_runtime::domain_host_to_ui(
        &netcatty_domain::models::Host {
            id: "host".into(),
            hostname: "example.invalid".into(),
            ..Default::default()
        },
    )];
    let first = super::NoteHostSource(&[], &hosts).resolve(&state, None);
    let same = super::NoteHostSource(&[], &hosts).resolve(&state, Some(&first));
    assert!(std::rc::Rc::ptr_eq(&first, &same));
    hosts[0].tags.push("production".into());
    let updated = super::NoteHostSource(&[], &hosts).resolve(&state, Some(&same));
    assert_eq!(updated[0].tags, ["production"]);
    assert!(first[0].tags.is_empty());
    assert!(super::NoteHostSource::default().resolve(&state, Some(&updated)).is_empty());
}

#[test]
fn format_toolbar_reserves_the_overflow_button_and_all_three_dividers() {
    use super::format_toolbar::inline_count;
    for (width, expected) in [(26.,0),(53.,0),(54.,1),(200.,5),(320.,9),(562.,17),(563.,19),(900.,19)] {
        assert_eq!(inline_count(width), expected, "width {width}");
    }
}

#[test]
fn notes_source_list_numbering_skips_pasted_bom_lines_without_losing_selection() {
    let input = "首\u{feff}\n一\n\u{feff}\n二\n\u{85}末";
    let out = wrap_markdown_syntax(input, "首".len(), input.len() - "末".len(), MarkdownAction::Number);
    assert_eq!(out.text, "首\n\u{feff}\n1. 一\n\u{feff}\n2. 二\n3. \u{85}\n末");
    assert_eq!(&out.text[out.selection_start..out.selection_end], "一\n\u{feff}\n2. 二\n3. \u{85}");
    let fallback = wrap_markdown_syntax("\u{feff}", 0, 3, MarkdownAction::Task);
    assert_eq!(fallback.text, "\n- [ ] Task\n");
}
