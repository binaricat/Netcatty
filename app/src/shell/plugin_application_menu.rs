//! One application-wide menu, owned by the primary shell. AppKit gets a
//! dedicated submenu. Platforms without a menu bar use the shared top strip.
use super::NetcattyShell;
use crate::{
    runtime::plugin_host_views as views,
    theme::{NetcattyTokens, ResolvedThemeMode},
};
use gpui_kit::{component::tooltip::Tooltip, *};
use netcatty_transport::plugin_host::HostCommandContribution;
use netcatty_ui::{
    i18n::Messages,
    overlay::MenuTriggerBounds,
    prelude::{NcContextMenu, NcContextMenuEntry},
};
use serde_json::{Value, json};

#[cfg(target_os = "macos")]
mod macos;

struct ApplicationMenu {
    owner: AnyWindowHandle,
    shell: WeakEntity<NetcattyShell>,
    rows: Vec<HostCommandContribution>,
    title: String,
    dark: bool,
    open: bool,
    #[cfg(target_os = "macos")]
    native: Option<macos::Installed>,
}
impl Global for ApplicationMenu {}

pub(super) fn install(window: &Window, cx: &mut Context<NetcattyShell>) {
    let shell = cx.weak_entity();
    cx.set_global(ApplicationMenu {
        owner: window.window_handle(),
        shell,
        rows: vec![],
        title: String::new(),
        dark: false,
        open: false,
        #[cfg(target_os = "macos")]
        native: None,
    });
}

fn application_context() -> Value {
    json!({"netcatty.surface": "application"})
}

pub(super) fn update_appearance(tokens: &NetcattyTokens, cx: &mut App) {
    let Some(menu) = cx.try_global::<ApplicationMenu>() else {
        return;
    };
    let dark = tokens.resolved_mode == ResolvedThemeMode::Dark;
    if menu.dark != dark || menu.title != Messages::current(cx).text("settings.plugins.title") {
        cx.global_mut::<ApplicationMenu>().dark = dark;
        refresh_plugin_application_menu(cx);
    }
}

pub(crate) fn refresh_plugin_application_menu(cx: &mut App) {
    if !cx.has_global::<ApplicationMenu>() {
        return;
    }
    let mut rows = views::menus(cx, &application_context());
    rows.retain(|row| row.location == "application");
    rows.sort_by(|a, b| {
        a.group
            .cmp(&b.group)
            .then_with(|| a.order().total_cmp(&b.order()))
            .then_with(|| a.menu_id.cmp(&b.menu_id))
    });
    let title = Messages::current(cx)
        .text("settings.plugins.title")
        .to_string();
    let menu = cx.global_mut::<ApplicationMenu>();
    menu.title = title;
    menu.rows = rows;
    menu.open = false;
    #[cfg(target_os = "macos")]
    {
        // Detach first so a queued click cannot address a replacement item.
        menu.native.take();
        let has_rows = !menu.rows.is_empty();
        macos::ensure_default_menu(cx);
        if has_rows {
            let installed = macos::Installed::new(cx);
            cx.global_mut::<ApplicationMenu>().native = installed;
        }
    }
    cx.refresh_windows();
}

fn starts_group(rows: &[HostCommandContribution], index: usize) -> bool {
    index > 0 && rows[index - 1].group != rows[index].group
}

fn dispatch(row: HostCommandContribution, alternate: bool, window: &mut Window, cx: &mut App) {
    let menu = cx.global::<ApplicationMenu>();
    if !row.enabled
        || !menu.rows.contains(&row)
        || menu.owner.window_id() != window.window_handle().window_id()
    {
        return;
    }
    let _ = menu.shell.clone().update(cx, |shell, cx| {
        shell.run_plugin_menu(row, alternate, application_context(), window, cx)
    });
}

fn close(_: &mut Window, cx: &mut App) {
    cx.global_mut::<ApplicationMenu>().open = false;
    cx.refresh_windows();
}

pub(crate) fn application_menu_button<V: 'static>(
    tokens: &NetcattyTokens,
    window: &Window,
    cx: &mut Context<V>,
    render_button: impl FnOnce(
        bool,
        fn(&mut V, &mut Window, &mut Context<V>),
        &mut Context<V>,
    ) -> Stateful<Div>,
) -> Option<AnyElement> {
    let menu = cx.try_global::<ApplicationMenu>()?;
    if menu.rows.is_empty() || menu.owner.window_id() != window.window_handle().window_id() {
        return None;
    }
    #[cfg(target_os = "macos")]
    if menu.native.is_some() {
        return None;
    }
    let title = SharedString::from(menu.title.clone());
    let trigger = MenuTriggerBounds::default();
    let open = menu.open;
    let mut button = render_button(
        open,
        |_, _, cx| {
            let menu = cx.global_mut::<ApplicationMenu>();
            menu.open = !menu.open;
            cx.notify();
        },
        cx,
    )
    .role(Role::Button)
    .aria_label(title.clone())
    .relative()
    .focusable()
    .tab_index(0)
    .tooltip(move |window, cx| Tooltip::new(title.clone()).build(window, cx))
    .child(trigger.marker());
    if open {
        let menu = cx.global::<ApplicationMenu>();
        let mut entries = vec![];
        for (i, row) in menu.rows.iter().enumerate() {
            if starts_group(&menu.rows, i) {
                entries.push(NcContextMenuEntry::Separator);
            }
            let target = row.clone();
            entries.push(
                NcContextMenuEntry::item(
                    format!("plugin-application-command-{i}"),
                    row.title.clone(),
                )
                .with_icon_element(views::menu_icon(cx, row, 16., tokens.foreground))
                .with_shortcut(row.shortcut.clone())
                .with_checkmark(row.checked == Some(true))
                .disabled(!row.enabled)
                .on_click(move |ev, window, cx| {
                    cx.stop_propagation();
                    close(window, cx);
                    dispatch(target.clone(), ev.modifiers().alt, window, cx)
                }),
            );
        }
        let popup = NcContextMenu::new(
            "plugin-application-popup",
            entries,
            &crate::ui_bridge::to_ui_tokens(tokens),
        )
        .trigger(&trigger)
        .on_close(close);
        button = button.child(
            deferred(div().absolute().right_0().top(px(30.)).child(popup))
                .with_priority(netcatty_ui::overlay::Z_CONTEXT_MENU),
        );
    }
    Some(button.into_any_element())
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
