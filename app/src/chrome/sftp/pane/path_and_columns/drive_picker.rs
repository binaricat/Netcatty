//! Local Windows drive roots are a picker. Remote drives and UNC shares
//! remain ordinary clickable segments and never enumerate the local machine.
use super::*;
use gpui_kit::base::{Popover, PopoverState};

#[cfg(all(test, feature = "ui-tests"))]
pub(super) struct TestDrives(pub u32);
#[cfg(all(test, feature = "ui-tests"))]
impl Global for TestDrives {}

fn mask(_cx: &App) -> u32 {
    #[cfg(all(test, feature = "ui-tests"))]
    if let Some(drives) = _cx.try_global::<TestDrives>() {
        return drives.0;
    }
    #[cfg(windows)]
    {
        // SAFETY: this reads a bitmask with no arguments or output pointers.
        // Zero (failure) produces an empty picker, never invented paths.
        unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() }
    }
    #[cfg(not(windows))]
    {
        0
    }
}

pub(super) fn render<V: 'static>(
    tokens: &NetcattyTokens,
    side: SftpPaneSide,
    tab_id: &str,
    label: String,
    chevron: bool,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let owner = cx.weak_entity();
    let p = side.id_prefix();
    let ui = *tokens;
    let trigger = path_button(
        div()
            .id(SharedString::from(format!("sftp-bc-{p}-0")))
            .debug_selector(move || format!("sftp-bc-{p}-0"))
            .role(Role::Button)
            .aria_label(label.clone())
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(2.))
            .px(px(4.))
            .h(px(20.))
            .rounded(px(4.))
            .hover(move |s| s.bg(ui.secondary.alpha(0.6)).text_color(ui.foreground))
            .child(label.clone())
            .child(Icon::new(IconName::ChevronDown).size(px(10.))),
        false,
        tokens,
    );
    let picker = Popover::new(SharedString::from(format!("sftp-drives-{p}-{tab_id}")))
        .trigger_with(move |_, _, _| trigger)
        .content(move |_, _, cx| {
            let popup = cx.weak_entity();
            let drives = mask(cx);
            div()
                .id("drive-list")
                .w(px(64.))
                .max_h(px(256.))
                .overflow_y_scroll()
                .p(px(4.))
                .bg(ui.popover)
                .border_1()
                .border_color(ui.border)
                .rounded(px(6.))
                .shadow_lg()
                .children((b'A'..=b'Z').filter_map(move |letter| {
                    if drives & (1 << (letter - b'A')) == 0 {
                        return None;
                    }
                    let drive = format!("{}:", letter as char);
                    let selected = drive.eq_ignore_ascii_case(&label);
                    let target = format!("{drive}\\");
                    let popup = popup.clone();
                    let owner = owner.clone();
                    let action = on_action.clone();
                    let id = format!("sftp-drive-{p}-{}", letter as char);
                    Some(path_button(
                        div()
                            .id(SharedString::from(id.clone()))
                            .debug_selector(move || id)
                            .role(Role::Button)
                            .aria_label(drive.clone())
                            .aria_selected(selected)
                            .w_full()
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(4.))
                            .text_size(px(12.))
                            .cursor_pointer()
                            .when(selected, |row| {
                                row.bg(ui.secondary).font_weight(FontWeight::MEDIUM)
                            })
                            .hover(move |row| row.bg(ui.secondary.alpha(0.6)))
                            .child(drive)
                            .on_click(move |_, w, cx| {
                                cx.stop_propagation();
                                let _ =
                                    popup.update(cx, |s: &mut PopoverState, cx| s.dismiss(w, cx));
                                let _ = owner.update(cx, |view, cx| {
                                    action(
                                        view,
                                        SftpAction::NavigateTo {
                                            side,
                                            path: target.clone(),
                                        },
                                        w,
                                        cx,
                                    );
                                });
                            }),
                        false,
                        &ui,
                    ))
                }))
        });
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .flex_shrink_0()
        .child(picker)
        .when(chevron, |row| {
            row.child(
                Icon::new(IconName::ChevronRight)
                    .size(px(12.))
                    .text_color(ui.muted_foreground.alpha(0.4)),
            )
        })
        .into_any_element()
}
