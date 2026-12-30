use crate::chrome::vault::notes::{NotesAction, NotesState, NotesSurface, render_notes_view};
use crate::shell::{ResizeLayoutGlobal, UiInputRegistry, ui_test_support::click};
use gpui_kit::{*, test::TestWindowExt};
use netcatty_ui::i18n::Messages;
use std::{borrow::Cow, sync::{Arc, Mutex}};

// NotesManager.tsx:1558 and application/i18n/locales/{en,zh-CN}/vault.ts.
const EMPTY: [&str; 2] = ["No notes in this notebook.", "这个笔记本里还没有笔记。"];
const MISS: [&str; 2] = ["No notes found.", "没有找到笔记。"];

// Anonymous GPUI text has no accessibility node. Tag its first glyph so a
// layout measurement alone cannot count as a paint. GPUI caches raster bounds,
// so each distinct line is observed only on its first paint in a fresh window.
#[derive(Default)]
struct TextProbe {
    lines: Mutex<Vec<String>>,
    painted: Mutex<Vec<String>>,
}

impl PlatformTextSystem for TextProbe {
    fn layout_line(&self, text: &str, size: Pixels, runs: &[FontRun]) -> LineLayout {
        let mut line = NoopTextSystem.layout_line(text, size, runs);
        if EMPTY.contains(&text) || MISS.contains(&text) || text == "Fixture note" {
            let mut lines = self.lines.lock().unwrap();
            lines.push(text.to_owned());
            line.runs[0].glyphs[0].id = GlyphId(2 + lines.len() as u32);
        }
        line
    }

    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> anyhow::Result<Bounds<DevicePixels>> {
        if let Some(index) = params.glyph_id.0.checked_sub(3) {
            let text = self.lines.lock().unwrap()[index as usize].clone();
            self.painted.lock().unwrap().push(text);
        }
        NoopTextSystem.glyph_raster_bounds(params)
    }

    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> anyhow::Result<()> { NoopTextSystem.add_fonts(fonts) }
    fn all_font_names(&self) -> Vec<String> { NoopTextSystem.all_font_names() }
    fn font_id(&self, font: &Font) -> anyhow::Result<FontId> { NoopTextSystem.font_id(font) }
    fn font_metrics(&self, id: FontId) -> FontMetrics { NoopTextSystem.font_metrics(id) }
    fn typographic_bounds(&self, id: FontId, glyph: GlyphId) -> anyhow::Result<Bounds<f32>> { NoopTextSystem.typographic_bounds(id, glyph) }
    fn advance(&self, id: FontId, glyph: GlyphId) -> anyhow::Result<Size<f32>> { NoopTextSystem.advance(id, glyph) }
    fn glyph_for_char(&self, id: FontId, ch: char) -> Option<GlyphId> { NoopTextSystem.glyph_for_char(id, ch) }
    fn rasterize_glyph(&self, p: &RenderGlyphParams, bounds: Bounds<DevicePixels>) -> anyhow::Result<(Size<DevicePixels>, Vec<u8>)> {
        NoopTextSystem.rasterize_glyph(p, bounds)
    }
    fn recommended_rendering_mode(&self, id: FontId, size: Pixels) -> TextRenderingMode {
        NoopTextSystem.recommended_rendering_mode(id, size)
    }
}

struct Sidebar {
    tokens: crate::theme::NetcattyTokens,
    state: NotesState,
    last: Option<NotesAction>,
    overlay: bool,
}

impl Render for Sidebar {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = self.overlay.then(|| self.state.selected_note_id.clone());
        div().w(px(320.)).h_full().child(render_notes_view(
            w.window_handle().window_id(), &self.tokens, &self.state, Default::default(), NotesSurface::Sidebar(editor),
            |s: &mut Self, action, _, cx| {
                if matches!(&action, NotesAction::SidebarBack) {
                    s.overlay = false;
                }
                s.last = Some(action.clone());
                s.state.apply(action);
                cx.notify();
            }, cx,
        ))
    }
}

#[::core::prelude::v1::test]
fn notes_sidebar_paints_empty_search_and_clear_and_routes_toolbar_actions() {
    let locales = ["en", "zh-CN"];
    let mut violations = Vec::new();
    for i in 0..2 {
        let probe = Arc::new(TextProbe::default());
        let app = TestAppContext::build_with_text_system(TestDispatcher::new(0), None, probe.clone());
        let (handle, view) = app.update(|cx| {
            gpui_kit::init(cx);
            UiInputRegistry::init(cx);
            ResizeLayoutGlobal::init(cx);
            let tokens = crate::theme::init_appearance(cx).read(cx).tokens();
            cx.set_global(Messages::for_locale(locales[i]));
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| Sidebar { tokens, state: NotesState::default(), last: None, overlay: false })
            }).unwrap()
        });
        let mut ui = VisualTestContext::from_window(handle, &app);
        let frame = |ui: &mut VisualTestContext| {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        };
        let press = |ui: &mut VisualTestContext, id| {
            ui.update(|_, cx| view.update(cx, |s, _| s.last = None));
            click(ui, id);
            ui.read(|cx| view.read(cx).last.clone())
        };
        let mut check_disabled = |ui: &mut VisualTestContext, locale, phase| {
            let before = ui.read(|cx| view.read(cx).state.expanded_groups.clone());
            for id in ["notes-collapse-all", "notes-expand-all"] {
                let action = press(ui, id);
                let after = ui.read(|cx| view.read(cx).state.expanded_groups.clone());
                if action.is_some() || after != before {
                    violations.push((locale, phase, id, action, after));
                }
            }
        };
        ui.update(|w, _| w.activate_window());
        frame(&mut ui);
        assert_eq!(*probe.painted.lock().unwrap(), [EMPTY[i]]);
        check_disabled(&mut ui, locales[i], "empty");
        assert!(press(&mut ui, "notes-export").is_none());
        assert!(matches!(press(&mut ui, "notes-tree-search-toggle"), Some(NotesAction::ToggleSearchPanel)));
        click(&mut ui, "notes-tree-search-row");
        ui.simulate_input("q");
        frame(&mut ui);
        assert!(ui.debug_bounds(EMPTY[i]).is_none());
        assert!(ui.debug_bounds(MISS[i]).is_some());
        assert!(press(&mut ui, "notes-export").is_none());
        // Change locale while filtered so clearing must paint a fresh, uncached line.
        ui.update(|_, cx| {
            cx.set_global(Messages::for_locale(locales[1-i]));
            view.update(cx, |_, cx| cx.notify());
        });
        frame(&mut ui);
        assert_eq!(*probe.painted.lock().unwrap(), [EMPTY[i], MISS[i], MISS[1-i]]);
        click(&mut ui, "notes-tree-search-row");
        ui.simulate_keystrokes("backspace");
        frame(&mut ui);
        assert!(ui.debug_bounds(MISS[1-i]).is_none());
        assert!(ui.debug_bounds(EMPTY[1-i]).is_some());
        assert_eq!(probe.painted.lock().unwrap().last().unwrap(), EMPTY[1-i]);
        assert!(matches!(press(&mut ui, "notes-new-folder"), Some(NotesAction::ToggleNewFolderInput)));
        assert!(ui.debug_bounds("notes-new-folder-row").is_some());
        press(&mut ui, "notes-new-folder");
        assert!(matches!(press(&mut ui, "notes-import"), Some(NotesAction::ImportMarkdown)));
        assert!(matches!(press(&mut ui, "notes-new"), Some(NotesAction::CreateNote)));
        ui.update(|_, cx| view.update(cx, |s, cx| {
            assert_eq!(s.state.notes.len(), 1);
            s.state.notes[0].title = "Fixture note".into();
            s.state.notes[0].group = "Shelf".into();
            s.state.groups = vec!["Shelf".into()];
            cx.notify();
        }));
        frame(&mut ui);
        assert!(matches!(press(&mut ui, "notes-export"), Some(NotesAction::ExportNotes)));
        assert!(matches!(press(&mut ui, "notes-expand-all"), Some(NotesAction::ExpandAllGroups)));
        assert!(ui.read(|cx| view.read(cx).state.expanded_groups.contains("Shelf")));
        assert_eq!(probe.painted.lock().unwrap().last().unwrap(), "Fixture note");
        click(&mut ui, "notes-tree-search-row");
        ui.simulate_input("q");
        frame(&mut ui);
        assert!(ui.debug_bounds(MISS[1-i]).is_some());
        check_disabled(&mut ui, locales[1-i], "filtered");
        assert!(matches!(press(&mut ui, "notes-export"), Some(NotesAction::ExportNotes)));
        click(&mut ui, "notes-tree-search-row");
        ui.simulate_keystrokes("backspace");
        frame(&mut ui);
        assert!(ui.debug_bounds(MISS[1-i]).is_none());
        assert!(ui.read(|cx| view.read(cx).state.expanded_groups.contains("Shelf")));
        assert!(matches!(press(&mut ui, "notes-tree-search-toggle"), Some(NotesAction::ToggleSearchPanel)));
        assert!(matches!(press(&mut ui, "notes-collapse-all"), Some(NotesAction::CollapseAllGroups)));
        assert!(ui.read(|cx| view.read(cx).state.expanded_groups.is_empty()));
        assert!(matches!(press(&mut ui, "notes-expand-all"), Some(NotesAction::ExpandAllGroups)));
        assert!(ui.read(|cx| view.read(cx).state.expanded_groups.contains("Shelf")));
        // A previously expanded Vault outline must not take up the narrow overlay.
        ui.update(|_, cx| view.update(cx, |s, cx| {
            s.state.show_outline = true;
            s.overlay = true;
            cx.notify();
        }));
        frame(&mut ui);
        let back = ui.debug_bounds("sidebar-notes-back").unwrap();
        let title = ui.debug_bounds("note-title-input-wrap").unwrap();
        assert_eq!(title.left() - back.left(), px(10.));
        assert!(ui.debug_bounds("note-outline").is_none());
        let trigger = ui.debug_bounds("note-toggle-preview").unwrap();
        click(&mut ui, "note-toggle-preview");
        let item = ui.debug_bounds("note-mode-opt-Live Preview").unwrap();
        assert!(item.top() >= trigger.bottom(), "{item:?} {trigger:?}");
        click(&mut ui, "note-mode-opt-Reading Mode");
        click(&mut ui, "note-export-menu-btn");
        let export = ui.debug_bounds("note-menu-export-md").unwrap();
        assert!(export.top() >= trigger.bottom(), "{export:?} {trigger:?}");
        ui.simulate_keystrokes("escape");
        frame(&mut ui);
        assert!(matches!(press(&mut ui, "sidebar-notes-back"), Some(NotesAction::SidebarBack)));
        assert!(ui.debug_bounds("notes-new").is_some());
        assert!(ui.read(|cx| view.read(cx).state.show_outline));
        app.quit();
    }
    assert!(violations.is_empty(), "disabled toolbar clicks: {violations:?}");
}

#[cfg(target_os="macos")]
mod parity;
mod tree;
mod dollar_math;
mod image_actions;
