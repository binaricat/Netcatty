use super::*;
use std::cell::Cell;
use gpui_kit::base::input::InputEditsEvent;
use netcatty_editor_core::scope_edits::Edit;
use gpui_kit::component::{input::{Textarea, TextareaState}, Sizable as _};

/// Detect `(display_language, short_badge)` from filename or full path (`sftp-026`, `sftp-064`, `sftp-744`).
pub fn detect_language(filename_or_path: &str) -> (&'static str, &'static str) {
    let lang_id = get_language_id(filename_or_path);
    for entry in SUPPORTED_LANGUAGE_TABLE {
        if entry.id == lang_id {
            return (entry.name, entry.badge);
        }
    }
    ("Plain Text", "TXT")
}

#[allow(dead_code)]
pub(super) fn language_badge_color(badge: &str, tokens: &NetcattyTokens) -> Hsla {
    match badge {
        "RS" | "TOML" | "HTML" => rgb(AMBER_400).into(),
        "TS" | "JS" | "GO" | "CSS" => rgb(BLUE_400).into(),
        "SH" | "CONF" | "DIFF" => rgb(EMERALD_400).into(),
        "YML" | "JSON" | "MD" => rgb(SKY_400).into(),
        "PY" | "SQL" | "C" | "CPP" => rgb(VIOLET_400).into(),
        "INI" | "DOCK" => rgb(TEAL_400).into(),
        _ => tokens.muted_foreground,
    }
}

/// Backward-compatible wrapper mapping display name or language ID to GPUI highlighter slug.
pub fn gpui_language_slug(display_language: &str) -> &'static str {
    language_id_to_gpui_slug(display_language)
}

pub(super) type EditorChangeCb = Rc<dyn Fn(String, EditorViewState, &mut Window, &mut App) + 'static>;
pub(super) type FindChangeCb = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;
pub(super) type FindEnterCb = Rc<dyn Fn(bool, &mut Window, &mut App) + 'static>;

pub(super) struct TabEditorBinding {
    #[cfg(all(test, feature = "ui-tests"))]
    renders: usize,
    pub(super) language_tools: Rc<javascript::Services>,
    pub(super) viewport: Option<Pixels>,
    pub(super) minimap: minimap::DocumentMap,
    pub(super) brackets:brackets::Brackets,
    pub(super) focus_scope:FocusHandle,
    pub(super) find_resize: Option<(Pixels,f32)>,
    pub(super) owner: EntityId,
    pub(super) window_id: WindowId,
    pub(super) entity: Entity<EditorState>,
    pub(super) _subscription: Subscription,
    _edit_subscription: Subscription,
    pub(super) pending_edits: Rc<Cell<Vec<Edit>>>,
    pub(super) last_content: String,
    pub(super) comment_language: String,
    pub(super) last_language_slug: &'static str,
    pub(super) last_line_numbers: bool,
    pub(super) last_word_wrap: bool,
    pub(super) last_readonly: bool,
    pub(super) last_show_whitespace: bool,
    pub(super) find_edit_revision: u64,
    pub(super) cursor_history: RefCell<line_operations::CursorHistory>,
    _cursor_observer: Subscription,
    pub(super) selections: Rc<RefCell<comment_selections::Selections>>,
    pub(super) skip_prefix: search_matches::Prefix,
    pub(super) occurrence_word: Option<std::ops::Range<usize>>,
    pub(super) find_marks: Option<search_matches::PaintedMatches>,
    pub(super) preserve_find_selection: std::cell::Cell<bool>,
    pub(super) find_field: Option<WeakEntity<TextareaState>>,
    pub(super) replace_field: Option<WeakEntity<TextareaState>>,
    pub(super) on_change: Rc<RefCell<EditorChangeCb>>,
}

pub(super) struct FindInputBinding {
    last_query: String,
    pub(super) entity: Entity<TextareaState>,
    pub(super) _subscription: Subscription,
    pub(super) focus_revision: Option<u64>,
    pub(super) on_change: Rc<RefCell<FindChangeCb>>,
    pub(super) on_enter: Rc<RefCell<FindEnterCb>>,
}

#[derive(Default)]
pub(super) struct CodeEditorRuntimeGlobal {
    pub(super) tabs: HashMap<String, TabEditorBinding>,
}

impl Global for CodeEditorRuntimeGlobal {}

pub fn release_closed_editor_surfaces(state: &CodeEditorState, owner: EntityId, cx: &mut App) {
    if cx.try_global::<CodeEditorRuntimeGlobal>().is_some() {
        let modal = state.modal.as_ref().map(|m| format!("modal-{}", m.instance_id));
        cx.global_mut::<CodeEditorRuntimeGlobal>().tabs.retain(|id, binding| {
            binding.owner != owner || modal.as_ref() == Some(id) || state.tabs.iter().any(|tab| &tab.id == id)
        });
    }
}

gpui_kit::actions!(document_find, [FocusPeerField, FocusDocument]);

struct FindFieldKeys;
impl Global for FindFieldKeys {}

fn register_find_field_keys(cx: &mut App) {
    if !cx.has_global::<FindFieldKeys>() {
        cx.bind_keys([
            KeyBinding::new("tab", FocusPeerField, Some("FindWithReplace > Input")),
            KeyBinding::new("shift-tab", FocusPeerField, Some("ReplaceField > Input")),
            KeyBinding::new(
                if cfg!(target_os = "macos") { "cmd-down" } else { "ctrl-down" },
                FocusDocument,
                Some("DocumentFind > Input"),
            ),
        ]);
        cx.set_global(FindFieldKeys);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
impl CodeEditorState {
    pub(crate) fn mounted_surface_stats(&self, id: &str, cx: &App) -> (EntityId, usize) {
        let binding = &cx.global::<CodeEditorRuntimeGlobal>().tabs[id];
        (binding.entity.entity_id(), binding.renders)
    }

    pub(crate) fn modal_query_input(&self, replace: bool, cx: &App) -> Entity<TextareaState> {
        let key = format!("modal-{}", self.modal.as_ref().unwrap().instance_id);
        let binding = &cx.global::<CodeEditorRuntimeGlobal>().tabs[&key];
        let input = if replace { &binding.replace_field } else { &binding.find_field };
        input.as_ref().unwrap().upgrade().unwrap()
    }
}

pub(super) fn query_field_height(text: &str) -> f32 {
    25. + 19. * text.bytes().filter(|&b| b == b'\n').take(5).count() as f32
}

/// Editable find and replace fields support pasted lines and Ctrl+Enter.
#[derive(IntoElement)]
pub(super) struct EditorBoundQueryInput {
    pub(super) controls: Option<AnyElement>,
    pub(super) on_replace_all: Option<FindEnterCb>,
    pub(super) replace_open: bool,
    pub(super) registry_key: &'static str,
    pub(super) document_key: String,
    pub(super) focus_revision: Option<u64>,
    pub(super) placeholder: &'static str,
    pub(super) query: String,
    pub(super) tokens: UiTokens,
    pub(super) on_change: FindChangeCb,
    pub(super) on_enter: FindEnterCb,
}

impl RenderOnce for EditorBoundQueryInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let field_key = SharedString::from(format!("{}:{}", self.document_key, self.registry_key));
        let binding = window.use_keyed_state(field_key, cx, |window, cx| {
            let entity = cx.new(|cx| {
                let mut field = TextareaState::new(window, cx).rows(1).soft_wrap(false).placeholder(self.placeholder);
                field.set_value(self.query.clone(), window, cx);
                field
            });
            let on_change = Rc::new(RefCell::new(self.on_change.clone()));
            let on_enter = Rc::new(RefCell::new(self.on_enter.clone()));
            let change = on_change.clone();
            let enter = on_enter.clone();
            let subscription =
                window.subscribe(&entity, cx, move |input, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::Change => {
                            let value = input.read(cx).value().to_string();
                            let notify = change.borrow().clone();
                            notify(value, window, cx);
                        }
                        InputEvent::PressEnter { shift, .. } => {
                            let notify = enter.borrow().clone();
                            notify(*shift, window, cx);
                        }
                        _ => {}
                    }
                });
            FindInputBinding {
                last_query: self.query.clone(),
                entity,
                _subscription: subscription,
                focus_revision: None,
                on_change,
                on_enter,
            }
        });
        let entity = binding.update(cx, |binding, cx| {
            *binding.on_change.borrow_mut() = self.on_change;
            *binding.on_enter.borrow_mut() = self.on_enter;
            // Preedit and even the frame that commits it can render before
            // InputEvent::Change reaches the shell. Replaying an unchanged
            // query here would erase both the draft and the accepted text.
            if binding.last_query != self.query {
                if binding.entity.read(cx).value().as_ref() != self.query.as_str() {
                    binding.entity.update(cx, |field, cx| {
                        field.set_value(self.query.clone(), window, cx);
                    });
                }
                binding.last_query = self.query.clone();
            }
            if self.focus_revision.is_some() && binding.focus_revision != self.focus_revision {
                binding.focus_revision = self.focus_revision;
                binding.entity.update(cx, |field, cx| {
                    field.focus(window, cx);
                    field.select_all(window, cx);
                });
            }
            binding.entity.clone()
        });
        register_find_field_keys(cx);
        let finding = self.registry_key == "editor.find";
        if let Some(tab) = cx.global_mut::<CodeEditorRuntimeGlobal>().tabs.get_mut(&self.document_key) {
            if finding {
                tab.find_field = Some(entity.downgrade());
            } else {
                tab.replace_field = Some(entity.downgrade());
            }
        }
        let context = if !finding {
            "DocumentFind ReplaceField"
        } else if self.replace_open {
            "DocumentFind FindWithReplace"
        } else {
            "DocumentFind"
        };
        let doc = self.document_key;
        let peer = doc.clone();
        let ime = entity.clone();
        let enter = binding.read(cx).on_enter.clone();
        let id = self.registry_key;
        let focused = entity.focus_handle(cx).is_focused(window);
        let line_break = entity.clone();
        let secondary = entity.clone();
        let height = query_field_height(&self.query);
        let replace_all = self.on_replace_all;
        div()
            .debug_selector(move || id.into())
            .key_context(context)
            .capture_action(move |_: &FocusPeerField, window, cx| {
                cx.stop_propagation();
                if ime.read(cx).is_composing() {
                    return;
                }
                let Some(tab) = cx.global::<CodeEditorRuntimeGlobal>().tabs.get(&peer) else { return };
                let input = if finding { &tab.replace_field } else { &tab.find_field };
                if let Some(field) = input.as_ref().and_then(|weak| weak.upgrade()) {
                    field.update(cx, |field, cx| field.focus(window, cx));
                }
            })
            .capture_action(move |_: &FocusDocument, window, cx| {
                cx.stop_propagation();
                search_matches::focus_document(&doc, window, cx);
            })
            .capture_key_down(move |event, window, cx| {
                let key = &event.keystroke;
                if key.key == "enter" && key.modifiers == Modifiers::control() {
                    cx.stop_propagation();
                    window.prevent_default();
                    line_break.update(cx, |field, cx| field.replace("\n", window, cx));
                }
            })
            .capture_action(move |action: &gpui_kit::base::input::Enter, window, cx| {
                cx.stop_propagation();
                if !action.secondary {
                    let callback = enter.borrow().clone();
                    callback(action.shift, window, cx);
                } else if cfg!(target_os = "macos") {
                    if let Some(callback) = &replace_all {
                        callback(false, window, cx);
                    }
                } else {
                    secondary.update(cx, |field, cx| field.replace("\n", window, cx));
                }
            })
            .w_full()
            .h(px(height))
            .px(px(3.0))
            .flex()
            .items_start()
            .pt(px(2.))
            .bg(self.tokens.card)
            .border_1()
            .border_color(if focused {
                self.tokens.primary
            } else {
                self.tokens.border
            })
            .child(
                div().flex_1().min_w_0().child(Textarea::new(&entity)
                    .xsmall()
                    .line_height(px(19.))
                    .aria_label(self.placeholder)
                    .appearance(false)
                    .h(px(height - 5.))
                    .p_0()
                    .text_size(px(13.0))
                    .text_color(self.tokens.foreground)),
            )
            .children(self.controls)
    }
}

/// Real editable Monaco-grade GPUI `EditorState` surface:
/// - Switches language IN-PLACE via `set_highlighter` (preserving undo stack & scroll, `sftp-083`).
/// - Installs custom `editor_highlighter_factory` for Nginx, INI & Tree-sitter (`sftp-063`).
/// - Locks read-only while `saving` or `loading` (`sftp-067`).
/// - Auto-focuses on mount (`sftp-076`), restores `initial_view_state` (`sftp-073`), captures
///   cursor/selection/scroll on edit (`sftp-029`), disables `scroll_beyond_last_line` (`sftp-092`).
#[derive(IntoElement)]
pub(super) struct EditorBoundSurface {
    pub(super) focus_scope:FocusHandle,
    pub(super) owner: EntityId,
    pub(super) tab_id: String,
    pub(super) line_ending: LineEnding,
    pub(super) content: String,
    pub(super) language_id: String,
    pub(super) font_size_px: f32,
    pub(super) show_line_numbers: bool,
    pub(super) word_wrap: bool,
    pub(super) readonly: bool,
    pub(super) show_whitespace: bool,
    pub(super) find_edit_revision: u64,
    pub(super) replacement_selection: Option<std::ops::Range<usize>>,
    pub(super) find_marks: search_matches::Matches,
    pub(super) initial_view_state: Option<EditorViewState>,
    pub(super) ui_tokens: UiTokens,
    pub(super) on_change: EditorChangeCb,
}

impl RenderOnce for EditorBoundSurface {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let input_owner = window.window_handle().window_id();
        if cx.try_global::<CodeEditorRuntimeGlobal>().is_none() {
            cx.set_global(CodeEditorRuntimeGlobal::default());
            cx.on_window_closed(|cx, closed| {
                cx.global_mut::<CodeEditorRuntimeGlobal>()
                    .tabs
                    .retain(|_, binding| binding.window_id != closed);
            }).detach();
        }

        let desired_lang_slug = language_id_to_gpui_slug(&self.language_id);
        let existing_entity = cx
            .global::<CodeEditorRuntimeGlobal>()
            .tabs
            .get(&self.tab_id)
            .filter(|binding| binding.window_id==input_owner)
            .map(|b| b.entity.clone());

        let mut replaced_document = false;
        let entity = if let Some(existing) = existing_entity {
            let mut undoable=false;
            let mut sync_content = false;
            let mut sync_lang = false;
            let mut sync_line_numbers = false;
            let mut sync_word_wrap = false;
            let mut sync_readonly = false;
            let mut sync_whitespace = false;

            if let Some(binding) = cx
                .global_mut::<CodeEditorRuntimeGlobal>()
                .tabs
                .get_mut(&self.tab_id)
            {
                undoable=binding.find_edit_revision!=self.find_edit_revision;
                binding.find_edit_revision=self.find_edit_revision;
                *binding.on_change.borrow_mut() = self.on_change;
                #[cfg(all(test, feature = "ui-tests"))]
                { binding.renders += 1; }
                if binding.last_content != self.content {
                    binding.skip_prefix.set(None);
                    *binding.cursor_history.get_mut() = Default::default();
                    binding.selections.borrow_mut().clear();
                    binding.last_content = self.content.clone();
                    sync_content = true;
                }
                if binding.comment_language != self.language_id {
                    binding.skip_prefix.set(None);
                    binding.comment_language.clone_from(&self.language_id);
                }
                if binding.last_language_slug != desired_lang_slug {
                    binding.last_language_slug = desired_lang_slug;
                    sync_lang = true;
                }
                if binding.last_line_numbers != self.show_line_numbers {
                    binding.last_line_numbers = self.show_line_numbers;
                    sync_line_numbers = true;
                }
                if binding.last_word_wrap != self.word_wrap {
                    binding.last_word_wrap = self.word_wrap;
                    sync_word_wrap = true;
                }
                if binding.last_readonly != self.readonly {
                    binding.last_readonly = self.readonly;
                    sync_readonly = true;
                }
                if binding.last_show_whitespace != self.show_whitespace {
                    binding.last_show_whitespace = self.show_whitespace;
                    sync_whitespace = true;
                }

            }

            if sync_content && existing.read(cx).value().as_ref() != self.content.as_str() {
                replaced_document = true;
                existing.update(cx, |state,cx| {
                    if undoable {
                        state.replace_all(self.content.clone(), window, cx);
                        if let Some(selection) = self.replacement_selection.clone() {
                            state.set_selected_range(selection, cx);
                        }
                    } else {
                        state.set_value(self.content.clone(), window, cx);
                    }
                });
            }
            if sync_lang {
                // In-place syntax highlight switch preserves undo history & scroll (`sftp-083`)!
                existing.update(cx, |s, cx| s.set_highlighter(desired_lang_slug, cx));
            }
            if sync_line_numbers {
                let show = self.show_line_numbers;
                existing.update(cx, |s, cx| s.set_line_number(show, window, cx));
            }
            if sync_word_wrap {
                let wrap = self.word_wrap;
                existing.update(cx, |s, cx| s.set_soft_wrap(wrap, window, cx));
            }
            if sync_readonly {
                let ro = self.readonly;
                existing.update(cx, |s, cx| s.set_readonly(ro, cx));
            }
            if sync_whitespace {
                let ws = self.show_whitespace;
                existing.update(cx, |s, cx| s.set_show_whitespaces(ws, window, cx));
            }
            existing
        } else {
            let initial_content = self.content.clone();
            let show_nums = self.show_line_numbers;
            let wrap = self.word_wrap;
            let ro = self.readonly;
            let ws = self.show_whitespace;
            let view_state_init = self.initial_view_state;
            let selections = Rc::new(RefCell::new(comment_selections::Selections::default()));

            let minimap = minimap::DocumentMap::default();
            let brackets=brackets::Brackets::default();
            brackets.configure(language_id_to_monaco(&self.language_id),self.ui_tokens.is_dark);
            let language_tools = Rc::new(javascript::Services::default());
            let created = cx.new(|cx| {
                let mut st = EditorState::new(window, cx)
                    .language(desired_lang_slug)
                    .line_number(show_nums)
                    .soft_wrap(wrap)
                    .searchable(true)
                    .replaceable(true)
                    .indent_guides(true)
                    .auto_close(true)
                    .folding(true)
                    .show_whitespaces(ws)
                    .scroll_beyond_last_line(None)
                    .tab_size(TabSize {
                        tab_size: 2,
                        hard_tabs: false,
                    });
                st.set_highlighter_factory(minimap.highlighter_factory(brackets.clone()), cx);
                st.set_selection_focus(Some(self.focus_scope.clone()), cx);
                st.set_readonly(ro, cx);
                st.set_value(initial_content, window, cx);
                st.lsp_mut().completion_provider = Some(Rc::new(word_completion::Words(minimap.clone(), language_tools.clone())));
                if let Some(vs) = view_state_init {
                    transfer_view::restore(vs, &mut st, &selections, window, cx);
                }
                st
            });

            let change_slot = Rc::new(RefCell::new(self.on_change));
            // GPUI emits this just before Change. Keep only byte offsets, never
            // the per-cursor rope snapshots, and only for this change callback.
            let pending_edits = Rc::new(Cell::new(Vec::new()));
            let capture = pending_edits.clone();
            let edit_subscription = window.subscribe(
                &created, cx, move |_, event: &InputEditsEvent, _, _| {
                    capture.set(event.edits().iter().map(|(e, _)| Edit {
                        start: e.start_byte,
                        old_end: e.old_end_byte,
                        new_end: e.new_end_byte,
                    }).collect());
                },
            );
            let clear = pending_edits.clone();
            let change_sub = Rc::clone(&change_slot);
            let tab_id_sub = self.tab_id.clone();

            let subscription =
                window.subscribe(&created, cx, move |state, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        let (text, view_state) = {
                            let r = state.read(cx);
                            let pos = r.cursor_position();
                            let sel = r.selected_range();
                            let vs = EditorViewState {
                                cursor_line: pos.line as usize + 1,
                                cursor_col: pos.character as usize + 1,
                                scroll_y: r.scroll_y_f64(),
                                selection_start: sel.start,
                                selection_end: sel.end,
                                selection_reversed: r.is_selection_reversed(),
                                ..Default::default()
                            };
                            (r.value().to_string(), vs)
                        };
                        let active = state.read(cx).selected_range();
                        if let Some(binding) = cx
                            .global_mut::<CodeEditorRuntimeGlobal>()
                            .tabs
                            .get_mut(&tab_id_sub)
                        {
                            binding.skip_prefix.set(None);
                            *binding.cursor_history.get_mut() = Default::default();
                            let edits = binding.pending_edits.take();
                            binding.selections.borrow_mut().changed(&binding.last_content, &text, active, &edits);
                            // The find scope consumes this same batch in apply_mounted.
                            binding.pending_edits.set(edits);
                            binding.last_content = text.clone();
                            binding.preserve_find_selection.set(true);
                            binding.occurrence_word = None;
                            binding.minimap.invalidate();
                        }
                        let cb = Rc::clone(&change_sub.borrow());
                        cb(text, view_state, window, cx);
                        clear.take();
                    }
                });

            let cursor_observer = line_operations::CursorHistory::observe(
                &created, self.tab_id.clone(), window, cx,
            );
            let mut cursor_history = line_operations::CursorHistory::default();
            cursor_history.record(created.read(cx), &selections.borrow());
            cx.global_mut::<CodeEditorRuntimeGlobal>().tabs.insert(
                self.tab_id.clone(),
                TabEditorBinding {
                    #[cfg(all(test, feature = "ui-tests"))]
                    renders: 1,
                    language_tools,
                    viewport: None,
                    minimap,
                    brackets,
                    focus_scope:self.focus_scope.clone(),
                    find_resize: None,
                    owner: self.owner,
                    window_id:input_owner,
                    entity: created.clone(),
                    _subscription: subscription,
                    _edit_subscription: edit_subscription,
                    pending_edits,
                    last_content: self.content,
                    comment_language: self.language_id.clone(),
                    last_language_slug: desired_lang_slug,
                    last_line_numbers: self.show_line_numbers,
                    last_word_wrap: self.word_wrap,
                    last_readonly: self.readonly,
                    last_show_whitespace: self.show_whitespace,
                    find_edit_revision: self.find_edit_revision,
                    selections,
                    cursor_history: RefCell::new(cursor_history),
                    _cursor_observer: cursor_observer,
                    skip_prefix: Default::default(),
                    occurrence_word: None,
                    find_marks: None,
                    preserve_find_selection: Default::default(),
                    find_field: None,
                    replace_field: None,
                    on_change: change_slot,
                },
            );
            created
        };

        search_matches::paint(&self.tab_id, &entity, self.find_marks, cx);

        let family=netcatty_ui::input::document_font_family(cx);
        let text_system=cx.text_system();
        let document_font = text_system.resolve_font(&font(family));
        let measured_space = text_system.advance(document_font,px(self.font_size_px),' ').map(|advance|advance.width.as_f32()).unwrap_or(self.font_size_px * 0.6);
        let measured_digit=text_system.advance(document_font,px(self.font_size_px),'0')
            .map(|advance|advance.width.as_f32()).unwrap_or(self.font_size_px * 0.6);
        let binding = &cx.global::<CodeEditorRuntimeGlobal>().tabs[&self.tab_id];
        let map_width = minimap::width(binding.viewport, measured_digit, self.show_line_numbers, entity.read(cx).text().lines_len(),window.scale_factor());
        let map = binding.minimap.clone();
        let pointer_selections=binding.selections.clone();
        let select_document=binding.selections.clone();
        let pointer_editor=entity.clone();
        let brackets=binding.brackets.clone();
        let skip_prefix = binding.skip_prefix.clone();
        brackets.configure(language_id_to_monaco(&self.language_id),self.ui_tokens.is_dark);
        let language = match self.language_id.as_str() {
            "jsonc" => "jsonc",
            // JSON5 follows the Electron editor’s JSON alias.
            _ => language_id_to_monaco(&self.language_id),
        };
        javascript::bind(&entity, binding.language_tools.clone(), language, replaced_document, window, cx);
        map.track_visibility(entity.entity_id(), window, cx);
        // Bound input actions (e.g. Find and Select All) precede raw key-down.
        // Keep the capture subscription local to this mounted editor and its fields.
        let scope = self.focus_scope.clone();
        window.use_keyed_state(("mounted-document", entity.entity_id()), cx, |w, cx| {
            // The buffer survives a tab switch, but its focus belongs to the
            // visible pane. Restore it once on activation, never on every frame
            // where it could steal focus from Find or a confirmation dialog.
            entity.update(cx, |editor, cx| editor.focus(w, cx));
            let owner = w.window_handle();
            cx.intercept_keystrokes(move |event, window, cx| {
                if window.window_handle() == owner && !window.default_prevented()
                    && scope.contains_focused(window, cx)
                    && editor_close_shortcut(&event.keystroke, cx)
                {
                    window.prevent_default();
                    cx.stop_propagation();
                    window.dispatch_action(Box::new(CloseFocusedEditor), cx);
                }
            })
        });
        search_matches::bind_skip(&self.tab_id, &entity, skip_prefix, window, cx);
        let completions = word_completion::bind(&self.tab_id, &entity, self.ui_tokens, window, cx);
        line_operations::bind(&self.tab_id, &entity, window, cx);
        if map.logical_width() != map_width {
            window.on_next_frame(|w, _| w.refresh());
        }
        let paste_key=self.tab_id.clone();
        let undo_key=self.tab_id.clone();
        let redo_key=self.tab_id.clone();
        let above_key=self.tab_id.clone();
        let below_key=self.tab_id.clone();
        div()
            .id("editor-code-surface")
            .capture_action(move |_: &gpui_kit::base::input::SelectAll, _, _| select_document.borrow_mut().clear())
            .capture_action(move |_:&gpui_kit::base::input::Paste,w,cx|line_operations::paste(&paste_key,self.line_ending,w,cx))
            .capture_action(move |_:&gpui_kit::base::input::Undo,w,cx|comment_selections::observe_history(&undo_key,true,w,cx))
            .capture_action(move |_:&gpui_kit::base::input::Redo,w,cx|comment_selections::observe_history(&redo_key,false,w,cx))
            .capture_action(move |_:&gpui_kit::base::input::AddCursorAbove,w,cx|comment_selections::vertical(&above_key,false,w,cx))
            .capture_action(move |_:&gpui_kit::base::input::AddCursorBelow,w,cx|comment_selections::vertical(&below_key,true,w,cx))
            .debug_selector(|| "editor-code-surface".into())
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(self.ui_tokens.background)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                // Clicking a completion must not collapse the tracked cursors.
                div().size_full().flex().flex_col()
                    .capture_any_mouse_down(move |event, _, cx| {
                        pointer_selections.borrow_mut().mouse_down(pointer_editor.read(cx), event);
                    })
                    .child(
                        NcCodeEditor::new(&entity, &self.ui_tokens)
                            .document_colors()
                            .document_right_inset(map_width)
                            .bordered(false)
                            .readonly(self.readonly)
                            .font_size(self.font_size_px),
                    ),
            )
            .when(!self.show_whitespace,|r|r.child(whitespace::overlay(entity.clone(),self.ui_tokens.is_dark,measured_space)))
            .child(brackets.surface(entity.clone(),map.clone(),self.focus_scope,self.ui_tokens.primary))
            .child(map.element(entity, self.ui_tokens, map_width))
            .children(completions)
    }
}

#[path = "language_picker.rs"]
mod language_picker;
pub(super) use language_picker::{EditorLanguagePopover, clear_language_filter_input, language_filter_input};
