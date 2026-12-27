use super::*;
use netcatty_domain::models::{GroupConfig, HostAlgorithmOverrides};
use netcatty_transport::ssh_algorithms::{CATEGORIES, Category};
use netcatty_ui::i18n::Messages;

#[derive(Clone, Default, Debug)]
pub struct Editor {
    pub value: Option<HostAlgorithmOverrides>,
    pub legacy: Option<bool>,
    pub skip_ecdsa: Option<bool>,
    pub expanded: bool,
}

fn field(value: &HostAlgorithmOverrides, category: Category) -> Option<&Vec<String>> {
    match category {
        Category::Kex => &value.kex,
        Category::Cipher => &value.cipher,
        Category::Hmac => &value.hmac,
        Category::ServerHostKey => &value.server_host_key,
        Category::Compress => &value.compress,
    }
    .as_ref()
}

fn set(value: &mut HostAlgorithmOverrides, category: Category, list: Option<Vec<String>>) {
    let dest = match category {
        Category::Kex => &mut value.kex,
        Category::Cipher => &mut value.cipher,
        Category::Hmac => &mut value.hmac,
        Category::ServerHostKey => &mut value.server_host_key,
        Category::Compress => &mut value.compress,
    };
    *dest = list.filter(|names| !names.is_empty());
}

fn names(value: Option<&HostAlgorithmOverrides>, category: Category) -> Option<&Vec<String>> {
    value.and_then(|v| field(v, category))
}

impl Editor {
    fn store(&mut self, next: HostAlgorithmOverrides) {
        self.value = (CATEGORIES
            .into_iter()
            .any(|c| field(&next, c).is_some_and(|n| !n.is_empty()))
            || !next.extras.is_empty())
        .then_some(next);
    }
    fn toggle(
        &mut self,
        category: Category,
        name: &str,
        inherited: Option<&HostAlgorithmOverrides>,
        legacy: bool,
    ) {
        let mut selected = names(self.value.as_ref(), category)
            .or_else(|| names(inherited, category))
            .cloned()
            .unwrap_or_else(|| category.defaults(legacy).map(str::to_owned).collect());
        if selected.iter().any(|a| a == name) {
            selected.retain(|a| a != name);
        } else {
            selected.push(name.to_owned());
        }
        let mut next = inherited.cloned().unwrap_or_default();
        if let Some(local) = &self.value {
            for c in CATEGORIES {
                if let Some(v) = field(local, c) {
                    set(&mut next, c, Some(v.clone()));
                }
            }
            next.extras.extend(local.extras.clone());
        }
        set(&mut next, category, Some(selected));
        self.store(next);
    }
    fn reset(&mut self, category: Category, inherited: Option<&HostAlgorithmOverrides>) {
        let mut next = self.value.clone().unwrap_or_default();
        set(&mut next, category, names(inherited, category).cloned());
        self.store(next);
    }
}

fn title(m: Messages, category: Category) -> &'static str {
    m.text(match category {
        Category::Kex => "hostDetails.algorithms.category.kex",
        Category::Cipher => "hostDetails.algorithms.category.cipher",
        Category::Hmac => "hostDetails.algorithms.category.hmac",
        Category::ServerHostKey => "hostDetails.algorithms.category.serverHostKey",
        Category::Compress => "hostDetails.algorithms.category.compress",
    })
}

/// Groups keep their flag inputs in the same registry as the rest of the group form.
pub(super) fn card(input_owner: gpui_kit::WindowId,
    draft: &Editor,
    inherited: &GroupConfig,
    group: bool,
    ui: &UiTokens,
    cx: &App,
) -> NcSectionCard {
    let m = Messages::current(cx);
    let mut card =
        NcSectionCard::new(m.text("hostDetails.section.sshAlgorithms"), ui).icon(IconName::ShieldAlert);
    let mut legacy = false;
    for (key, label, hint, local, parent) in [
        (
            KEY_GROUP_LEGACY,
            "hostDetails.legacyAlgorithms",
            "hostDetails.legacyAlgorithms.desc",
            draft.legacy,
            inherited.legacy_algorithms,
        ),
        (
            KEY_GROUP_SKIP_ECDSA,
            "hostDetails.skipEcdsaHostKey",
            "hostDetails.skipEcdsaHostKey.desc",
            draft.skip_ecdsa,
            inherited.skip_ecdsa_host_key,
        ),
    ] {
        let flag = if group {
            UiInputRegistry::value(input_owner, key, cx).parse::<bool>().ok()
        } else {
            local
        };
        let checked = flag.or(parent).unwrap_or(false);
        let id = if group {
            key
        } else if key == KEY_GROUP_LEGACY {
            "host-aside-legacy-algorithms"
        } else {
            "host-aside-skip-ecdsa"
        };
        card = card.child(help_setting_row(
            ui,
            m.text(label),
            Some(m.text(hint)),
            NcSwitch::new(id, checked, ui).on_change(move |value, w, cx| {
                if group {
                    UiInputRegistry::set_value(key, if value { "true" } else { "false" }, w, cx);
                    cx.refresh_windows();
                } else {
                    HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
                        if key == KEY_GROUP_LEGACY {
                            s.ssh_algorithms.legacy = Some(value);
                        } else {
                            s.ssh_algorithms.skip_ecdsa = Some(value);
                        }
                    });
                }
            }),
        ));
        if key == KEY_GROUP_LEGACY {
            legacy = checked;
            if checked {
                card = card.child(
                    div()
                        .rounded_md()
                        .p_2()
                        .border_1()
                        .border_color(hsla(0.13, 0.9, 0.5, 0.2))
                        .bg(hsla(0.13, 0.9, 0.5, 0.1))
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .size(px(14.))
                                .text_color(rgb(0xeab308)),
                        )
                        .text_xs()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(rgb(if ui.is_dark { 0xfacc15 } else { 0xca8a04 }))
                                .child(m.text("hostDetails.legacyAlgorithms.warning")),
                        ),
                );
            }
        }
    }
    let label = m.text("hostDetails.algorithms.advanced");
    let customized = m.text("hostDetails.algorithms.customized");
    card = card.child(
        NcButton::new("ssh-algorithms-expand", ui)
            .variant(NcButtonVariant::Ghost)
            .size(NcButtonSize::Compact)
            .full_width()
            .accessibility_label(label)
            .content(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .gap(px(6.))
                    .items_center()
                    .text_size(px(12.))
                    .text_color(ui.muted_foreground)
                    .child(label)
                    .when(draft.value.is_some(), |row| {
                        row.child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(if ui.is_dark { 0xfacc15 } else { 0xca8a04 }))
                                .child(format!("({customized})")),
                        )
                    }),
            )
            .trailing_icon(if draft.expanded {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            })
            .on_click(move |_, _, cx| {
                HostAsideInteractiveState::update(input_owner, cx, |s| {
                    s.ssh_algorithms.expanded = !s.ssh_algorithms.expanded
                })
            }),
    );
    if !draft.expanded {
        return card;
    }
    card = card.child(
        div()
            .text_xs()
            .text_color(ui.muted_foreground)
            .child(m.text("hostDetails.algorithms.advanced.desc")),
    );
    let inherited = inherited.algorithms.as_ref();
    let display = draft.value.as_ref().or(inherited);
    if draft.value.is_none() {
        let categories = CATEGORIES
            .into_iter()
            .filter(|&c| names(inherited, c).is_some_and(|n| !n.is_empty()))
            .map(|c| title(m, c))
            .collect::<Vec<_>>();
        if !categories.is_empty() {
            card = card.child(
                div()
                    .p_2()
                    .rounded_md()
                    .text_xs()
                    .border_1()
                    .border_color(hsla(0.60, 0.91, 0.6, 0.2))
                    .bg(hsla(0.60, 0.91, 0.6, 0.1))
                    .text_color(rgb(if ui.is_dark { 0x93c5fd } else { 0x1d4ed8 }))
                    .child(
                        m.text("hostDetails.algorithms.inheritedNotice")
                            .replace("{categories}", &categories.join(", ")),
                    ),
            );
        }
    }
    let inherited = inherited.cloned().map(std::rc::Rc::new);
    for c in CATEGORIES {
        let modified = names(draft.value.as_ref(), c)
            .is_some_and(|n| !n.is_empty() && Some(n) != names(inherited.as_deref(), c));
        let mut header = div().flex().items_center().justify_between().child(
            div()
                .flex()
                .gap_1()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .child(title(m, c))
                .when(modified, |this| {
                    this.child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgb(0xca8a04))
                            .child(customized),
                    )
                }),
        );
        if modified {
            let upstream = inherited.clone();
            header = header.child(
                NcButton::new(
                    SharedString::from(format!("ssh-algorithm-reset-{}", c.key())),
                    ui,
                )
                .variant(NcButtonVariant::Ghost)
                .size(NcButtonSize::Xs)
                .label(m.text("hostDetails.algorithms.reset"))
                .on_click(move |_, _, cx| {
                    HostAsideInteractiveState::update(input_owner, cx, |s| {
                        s.ssh_algorithms.reset(c, upstream.as_deref())
                    })
                }),
            );
        }
        let rows = div()
            .flex()
            .flex_col()
            .gap_1()
            .children(c.supported().iter().map(|&algo| {
                let upstream = inherited.clone();
                let checked = names(display, c).map_or_else(
                    || c.defaults(legacy).any(|n| n == algo),
                    |n| n.iter().any(|a| a == algo),
                );
                NcCheckbox::new(
                    SharedString::from(format!("ssh-algorithm-{}-{algo}", c.key())),
                    checked,
                    ui,
                )
                .compact_monospace()
                .label(algo)
                .on_change(move |_, _, cx| {
                    HostAsideInteractiveState::update(input_owner, cx, |s| {
                        s.ssh_algorithms
                            .toggle(c, algo, upstream.as_deref(), legacy)
                    })
                })
            }));
        card = card.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(ui.border.alpha(0.6))
                .bg(ui.background)
                .child(header)
                .child(rows),
        );
    }
    card
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn last_selection_clears_override_and_modern_edits_keep_legacy_ciphers_off() {
        let mut editor = Editor::default();
        editor.toggle(Category::Compress, "zlib", None, false);
        editor.toggle(Category::Compress, "none", None, false);
        assert_eq!(
            field(editor.value.as_ref().unwrap(), Category::Compress).unwrap(),
            &["zlib"]
        );
        editor.toggle(Category::Compress, "zlib", None, false);
        assert!(editor.value.is_none());
        editor.toggle(Category::Cipher, "aes128-ctr", None, false);
        let ciphers = field(editor.value.as_ref().unwrap(), Category::Cipher).unwrap();
        assert!(!ciphers.iter().any(|c| c.ends_with("cbc")));
        assert!(!ciphers.iter().any(|c| c == "aes128-ctr"));
        editor.reset(Category::Cipher, None);
        assert!(editor.value.is_none());
    }
}
