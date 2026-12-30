pub(crate) mod clipboard;
pub(crate) mod desktop_frame;
pub mod distro_avatar;
pub mod editor;
pub mod host_tree;
pub use netcatty_ui::i18n;
pub mod overlays;
pub mod plugins;
pub use netcatty_ui::protocol_visuals;
pub mod remote_desktop_pane;
pub mod settings;
pub mod sftp;
pub mod side_panel;
pub mod terminal_pane;
pub(crate) mod toolbar_customization;
mod top_picker;
pub mod top_tabs;
pub mod vault;
pub(crate) mod workspace_add_picker;

pub(crate) use netcatty_ui::shell_icon;

/// AppLogo.tsx draws the accent-colored square behind the original colored artwork.
pub(crate) fn app_logo(edge: f32, radius: f32, background: gpui_kit::Hsla) -> gpui_kit::Div {
    use gpui_kit::*;
    div()
        .size(px(edge))
        .flex_shrink_0()
        .rounded(px(radius))
        .bg(background)
        .overflow_hidden()
        .child(img("icons/app-logo-art.svg").size_full())
}

/// The vector uses the fixed AppWordmark.tsx viewBox, independent of the system font.
pub(crate) fn app_wordmark(
    height: f32,
    color: gpui_kit::Hsla,
    label: Option<&'static str>,
) -> gpui_kit::AnyElement {
    use gpui_kit::base::TestSupportExt;
    use gpui_kit::*;
    let width = px(height * (4285. / 896.));
    let mark = svg()
        .path("icons/app-wordmark.svg")
        .w(width)
        .h(px(height))
        .flex_shrink_0()
        .text_color(color);
    if let Some(name) = label {
        div()
            .id("app-about-wordmark")
            .role(Role::Image)
            .aria_label(name)
            .w(width)
            .h(px(height))
            .flex_shrink_0()
            .child(mark)
            .test_support()
            .into_any_element()
    } else {
        mark.debug_selector(|| "vault-brand-wordmark".into())
            .into_any_element()
    }
}
