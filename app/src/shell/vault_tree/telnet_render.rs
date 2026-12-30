use super::*;
use crate::shell::ui_test_support::{OfflineHome, click, window_with_app};
use gpui_kit::{*, test::TestWindowExt};
use netcatty_domain::models::{BuiltInHostProtocol, Host, HostProtocol};
use std::{borrow::Cow, sync::Mutex};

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
        if text.starts_with("lab ") || text.contains("@node") || text == "hidden" {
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

#[::core::prelude::v1::test]
fn filtered_telnet_rows_paint_and_select_the_sorted_hosts() {
    for mode in [VaultViewMode::Tree, VaultViewMode::Grid, VaultViewMode::List] {
        for query in ["lab", "alpha", "zulu"] {
            let root = tempfile::tempdir().unwrap();
            let probe = Arc::new(TextProbe::default());
            let test = TestAppContext::build_with_text_system(TestDispatcher::new(0), None, probe.clone());
            test.update(|cx| cx.set_global(OfflineHome(root.path().to_owned())));
            let (app, shell, mut ui) = window_with_app(root.path(), test);
            ui.update(|w, cx| shell.update(cx, |s, cx| {
                s.select_tab(VAULT_TAB_ID.into(), w, cx);
                s.vault_view_mode = mode;
                s.vault_sort_mode = VaultSortMode::Az;
                s.vault_multi_select = true;
                s.vault_search_input.update(cx, |i, cx| i.set_value(query, w, cx));
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut data = vault.payload().clone();
                data.hosts = [("z", "lab Zulu", 2321), ("x", "hidden", 2322), ("a", "lab Alpha", 2323)]
                    .map(|(id, label, port)| Host {
                        id: id.into(), label: label.into(), hostname: "node".into(),
                        protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Telnet)),
                        username: "legacy".into(), telnet_username: Some(id.into()),
                        telnet_port: Some(port), ..Default::default()
                    }).into();
                vault.replace_payload(data).unwrap();
                s.ungrouped_hosts = vault.to_ui_host_groups().into_iter().find(|g| g.path.is_empty()).unwrap().hosts;
                s.groups.clear();
                cx.notify();
            }));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            let tree = mode == VaultViewMode::Tree;
            let [a, z, x] = if tree {
                ["vault-tree-host-a", "vault-tree-host-z", "vault-tree-host-x"]
            } else {
                ["vault-host-card-a", "vault-host-card-z", "vault-host-card-x"]
            };
            assert!(ui.debug_bounds(x).is_none());
            let painted = probe.painted.lock().unwrap().clone();
            if query == "lab" {
                let (first, last) = (ui.debug_bounds(a).unwrap(), ui.debug_bounds(z).unwrap());
                assert!(first.top() < last.top() || (first.top() == last.top() && first.left() < last.left()));
                if tree {
                    assert_eq!(painted, ["lab Alpha", "a@node:2323", "lab Zulu", "z@node:2321"]);
                } else {
                    assert_eq!(painted, ["lab Alpha", "legacy@node", "lab Zulu"], "{mode:?}");
                }
                for (row, id) in [(a, "a"), (z, "z")] {
                    click(&mut ui, row);
                    ui.read(|cx| assert_eq!(shell.read(cx).vault_selected_hosts, HashSet::from([id.to_owned()])));
                    click(&mut ui, row);
                    ui.read(|cx| assert!(shell.read(cx).vault_selected_hosts.is_empty()));
                }
            } else {
                let (row, other, label, address) = if query == "alpha" {
                    (a, z, "lab Alpha", "a@node:2323")
                } else {
                    (z, a, "lab Zulu", "z@node:2321")
                };
                assert!(ui.debug_bounds(row).is_some());
                assert!(ui.debug_bounds(other).is_none());
                assert_eq!(painted, [label, if tree { address } else { "legacy@node" }], "{mode:?}");
            }
            app.quit();
        }
    }
}
