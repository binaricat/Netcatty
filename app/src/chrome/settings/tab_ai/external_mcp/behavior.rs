use super::*;

impl SettingsWindowView {
    pub(in crate::chrome::settings) fn open_behavior(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.mcp_dialog = Some(Dialog::Behavior);
        self.mcp_focus.behavior_scroll = ScrollHandle::new();
        let first = if self.settings_runtime.is_some() {
            "ai-mcp-alert"
        } else {
            "ai-external-mcp-mode"
        };
        w.focus(&self.select_trigger(first, cx), cx);
        cx.notify();
    }
}

/// Use only mounted controls. The server timeout disappears in persistent mode.
/// The footer and the header close button follow the last setting in DOM order.
pub(super) fn keyboard(
    base: NcDialog,
    body: Div,
    order: Vec<FocusHandle>,
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> (NcDialog, Div) {
    let f = &view.mcp_focus;
    let mut tab = super::dialog_order::TabOrder::default();
    let body = tab.rows(body, order);
    (
        tab.attach(base, &f.behavior_scroll, &f.dismiss_behavior, &f.close, cx),
        body,
    )
}
