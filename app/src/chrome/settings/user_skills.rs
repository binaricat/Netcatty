use super::*;
use crate::runtime::settings_runtime::skill_catalog::{self, Catalog};
use netcatty_ui::i18n::Messages;
use std::time::Duration;

#[derive(Default)]
pub(super) struct State {
    catalog: Option<Catalog>,
    error: Option<String>,
    loading: bool,
    delay: Option<Task<()>>,
}
pub(super) fn enter(view: &mut SettingsWindowView, cx: &mut Context<SettingsWindowView>) {
    let state = &mut view.user_skills;
    if state.delay.is_some() || state.catalog.is_some() || state.error.is_some() || state.loading {
        return;
    }
    state.delay = Some(cx.spawn(async move |this, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(520))
            .await;
        let _ = this.update(cx, |v, cx| load(v, false, cx));
    }));
}
pub(super) fn leave(view: &mut SettingsWindowView) {
    view.user_skills.delay.take();
}
fn load(view: &mut SettingsWindowView, open: bool, cx: &mut Context<SettingsWindowView>) {
    if view.user_skills.loading {
        return;
    }
    let Some(path) = view
        .settings_runtime
        .as_ref()
        .map(|s| s.root_dir().to_owned())
    else {
        view.user_skills.error = Some(
            Messages::current(cx)
                .text("ai.userSkills.unavailable")
                .into(),
        );
        cx.notify();
        return;
    };
    view.user_skills.loading = true;
    cx.notify();
    cx.spawn(async move |this, cx| {
        let result = cx
            .background_executor()
            .spawn(async move { skill_catalog::scan(&path) })
            .await;
        let _ = this.update(cx, |v, cx| {
            let state = &mut v.user_skills;
            state.loading = false;
            match result {
                Ok(c) => {
                    if open {
                        if let Ok(url) = url::Url::from_directory_path(&c.path) {
                            cx.open_url(url.as_str());
                        }
                    }
                    super::quick_messages::update_reserved(v.quick_editor.as_mut(), c.reserved());
                    crate::chrome::side_panel::ai_chat::skills_reloaded(&c, cx);
                    state.catalog = Some(c);
                    state.error = None;
                }
                Err(e) => {
                    state.catalog = None;
                    state.error = Some(e.to_string());
                }
            }
            cx.notify();
        });
    })
    .detach();
}
pub(super) fn section(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let m = Messages::current(cx);
    let t = view.tokens(cx);
    let ui = to_ui_tokens(&t);
    let state = &view.user_skills;
    let muted = t.muted_foreground.opacity(0.8);
    let mut actions = div().flex().items_center().gap(px(8.));
    for (id, key, icon, open) in [
        (
            "ai-user-skills-reload",
            "ai.userSkills.reload",
            IconName::RefreshCcw,
            false,
        ),
        (
            "ai-user-skills-open",
            "ai.userSkills.openFolder",
            IconName::FolderOpen,
            true,
        ),
    ] {
        actions = actions.child(
            NcButton::new(id, &ui)
                .variant(NcButtonVariant::Outline)
                .size(NcButtonSize::Sm)
                .font_size(px(14.))
                .label(m.text(key))
                .accessibility_label(m.text(key))
                .gap_px(px(8.))
                .icon(icon)
                .icon_size(px(14.))
                .disabled(state.loading)
                .on_click(cx.listener(move |v, _, _, cx| load(v, open, cx))),
        );
    }
    let mut info = div().flex().flex_col().gap(px(6.)).child(
        div()
            .text_size(px(12.))
            .line_height(px(20.))
            .text_color(muted)
            .child(m.text("ai.userSkills.description")),
    );
    if let Some(c) = &state.catalog {
        info = info.child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(3.))
                .text_size(px(12.))
                .text_color(muted)
                .child(format!("{}:", m.text("ai.userSkills.location")))
                .child(
                    div()
                        .font_family(MONO_FONT_FAMILY)
                        .child(c.path.display().to_string()),
                ),
        );
    }
    let summary = if state.loading {
        m.text("ai.userSkills.loading").to_string()
    } else if let Some(c) = &state.catalog {
        let ready = c.skills.iter().filter(|s| s.warnings.is_empty()).count();
        m.format(
            "ai.userSkills.summary",
            &[
                ("ready", &ready.to_string()),
                ("warnings", &(c.skills.len() - ready).to_string()),
            ],
        )
    } else {
        state
            .error
            .clone()
            .unwrap_or_else(|| m.text("ai.userSkills.unavailable").into())
    };
    let mut card = super::sections::padded_tools_card(&t).child(info).child(
        div()
            .debug_selector({
                let summary = summary.clone();
                move || format!("skills-summary-{summary}")
            })
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(muted)
            .child(summary),
    );
    if let Some(c) = &state.catalog {
        if c.skills.is_empty() {
            card = card.child(
                div()
                    .debug_selector(|| "skills-empty".into())
                    .border_t_1()
                    .border_color(t.border.opacity(0.6))
                    .pt(px(12.))
                    .text_size(px(14.))
                    .text_color(t.muted_foreground)
                    .child(m.text("ai.userSkills.empty")),
            );
        }
        let mut rows = div().flex().flex_col();
        for skill in &c.skills {
            let ready = skill.warnings.is_empty();
            let mut row = div()
                .debug_selector({
                    let dir = skill.directory.clone();
                    move || format!("skills-row-{dir}")
                })
                .border_t_1()
                .border_color(t.border.opacity(0.6))
                .py(px(12.))
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_start()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(skill.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .line_height(px(20.))
                                        .text_color(t.muted_foreground)
                                        .child(skill.description.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_family(MONO_FONT_FAMILY)
                                        .text_color(muted)
                                        .child(skill.directory.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if ready { ui.emerald() } else { ui.amber() })
                                .child(m.text(if ready {
                                    "ai.userSkills.status.ready"
                                } else {
                                    "ai.userSkills.status.warning"
                                })),
                        ),
                );
            if !ready {
                let mut warnings = div()
                    .mt(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .text_size(px(12.))
                    .text_color(ui.amber());
                for warning in &skill.warnings {
                    warnings = warnings.child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .child(
                                div()
                                    .mt(px(2.))
                                    .flex_shrink_0()
                                    .child(Icon::new(IconName::TriangleAlert).size(px(14.))),
                            )
                            .child(warning.clone()),
                    );
                }
                row = row.child(warnings);
            }
            rows = rows.child(row);
        }
        if !c.skills.is_empty() {
            card = card.child(rows);
        }
    }
    div()
        .id("ai-user-skills")
        .flex()
        .flex_col()
        .w_full()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(super::sections::section_header(
                    &t,
                    m.text("ai.userSkills.title"),
                ))
                .child(actions),
        )
        .child(card)
        .into_any_element()
}
