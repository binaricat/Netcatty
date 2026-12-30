use super::*;
use crate::chrome::distro_avatar::{render_host_distro_badge_with_override, AvatarSize};
use crate::chrome::i18n::Messages;
use crate::chrome::vault::host_picker::{self, control, TargetKind};
pub(crate) use crate::chrome::vault::host_picker::{TargetAction, TargetPicker};
pub(crate) use netcatty_domain::snippet_targets::matches_target;

pub(crate) fn target_count(
    options: Option<&SnippetItemOptions>,
    groups: &[HostGroup],
    ungrouped: &[HostEntry],
) -> usize {
    let Some(options) = options else {
        return 0;
    };
    ungrouped
        .iter()
        .map(|h| ("", h))
        .chain(
            groups
                .iter()
                .flat_map(|group| group.hosts.iter().map(move |h| (group.path.as_str(), h))),
        )
        .filter(|(group, h)| {
            h.protocol != crate::model::HostProtocol::Serial
                && matches_target(
                    &h.id,
                    group,
                    options.targets_all_hosts,
                    &options.target_ids,
                    options.target_groups.as_deref().unwrap_or_default(),
                )
        })
        .map(|(_, h)| &h.id)
        .collect::<BTreeSet<_>>()
        .len()
}

fn toggle_values(values: &mut Vec<String>, ids: &[String]) {
    if ids.iter().all(|id| values.contains(id)) {
        values.retain(|id| !ids.contains(id));
    } else {
        for id in ids {
            if !values.contains(id) {
                values.push(id.clone());
            }
        }
    }
}
impl SnippetsState {
    pub(crate) fn release_picker_inputs(&self, owner: WindowId, cx: &mut App) {
        if let Some(picker) = &self.target_picker {
            picker.release_inputs(owner, self.target_picker_revision, cx);
        }
    }

    // An embedded editor can reopen the same script with the same revision.
    // Drop both search fields before closing, toggling or replacing the picker.
    pub(crate) fn dispatch_target(&mut self, action: SnippetsAction, owner: WindowId, cx: &mut App) {
        if matches!(action, SnippetsAction::Target(TargetAction::Open(..) | TargetAction::Close)) {
            self.release_picker_inputs(owner, cx);
        }
        self.apply(action);
    }

    pub(super) fn begin_target_edit(&mut self, id: &str) {
        if self.draft.is_none()
            && self.editing_id.as_deref() == Some(id)
            && self.target_original.is_none()
        {
            self.target_original = Some((
                id.to_owned(),
                self.item_options.get(id).cloned().unwrap_or_default(),
            ));
        }
    }
    pub(super) fn cancel_target_edits(&mut self) {
        if let Some((id, original)) = self.target_original.take() {
            let opts = self.item_options.entry(id).or_default();
            opts.target_ids = original.target_ids;
            opts.target_ids_explicit = original.target_ids_explicit;
            opts.target_groups = original.target_groups;
            opts.targets_all_hosts = original.targets_all_hosts;
        }
    }
    pub fn saved_target_options(&self, id: &str) -> Option<&SnippetItemOptions> {
        self.target_original
            .as_ref()
            .filter(|(original, _)| original == id)
            .map(|(_, opts)| opts)
            .or_else(|| self.item_options.get(id))
    }
    pub(super) fn apply_target_action(&mut self, action: TargetAction) {
        match action {
            TargetAction::Open(id, kind, embedded) => {
                if self
                    .target_picker
                    .as_ref()
                    .is_some_and(|p| p.id == id && p.kind == kind)
                {
                    self.target_picker = None;
                    return;
                }
                self.target_picker_revision = self.target_picker_revision.wrapping_add(1);
                self.target_picker = Some(TargetPicker::new(id, kind, embedded));
            }
            TargetAction::Close => self.target_picker = None,
            action => {
                if matches!(&action, TargetAction::Hosts(_) | TargetAction::Group(_)) {
                    if let Some(id) = self.target_picker.as_ref().map(|p| p.id.clone()) {
                        self.begin_target_edit(&id);
                    }
                }
                let Some(p) = self.target_picker.as_mut() else {
                    return;
                };
                let options = if let Some(d) = self.draft.as_mut().filter(|d| d.item.id == p.id) {
                    &mut d.options
                } else {
                    self.item_options.entry(p.id.clone()).or_default()
                };
                match action {
                    TargetAction::Hosts(ids) if p.kind == TargetKind::Hosts => {
                        toggle_values(&mut options.target_ids, &ids);
                        options.target_ids_explicit = true;
                        options.targets_all_hosts = false;
                    }
                    TargetAction::Group(path) if p.kind == TargetKind::Groups => {
                        toggle_values(options.target_groups.get_or_insert_with(Vec::new), &[path]);
                        options.targets_all_hosts = false;
                    }
                    other => p.navigate(other),
                }
            }
        }
    }
}

pub(super) fn save_button<V: 'static>(
    ui: &UiTokens,
    cb: impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> NcButton {
    NcButton::new("snippet-target-save", ui)
        .variant(NcButtonVariant::Ghost)
        .size(NcButtonSize::IconSm)
        .icon(IconName::Check)
        .on_click(cx.listener(move |v, _, w, cx| cb(v, SnippetsAction::SaveEditor, w, cx)))
        .accessibility_label(Messages::current(cx).text("common.save"))
}

pub(crate) fn render_target_section<V: 'static>(
    ui: &UiTokens,
    state: &SnippetsState,
    item: &SnippetItem,
    groups: &[HostGroup],
    ungrouped: &[HostEntry],
    embedded: bool,
    callback: impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let m = Messages::current(cx);
    let opts = state.editing_options(&item.id).cloned().unwrap_or_default();
    let mut header = div().flex().flex_row().items_center().gap(px(3.)).child(
        div()
            .flex_1()
            .text_size(px(if embedded { 11. } else { 12. }))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(ui.muted_foreground)
            .child(m.text("snippets.targets.title")),
    );
    let open = |kind| SnippetsAction::Target(TargetAction::Open(item.id.clone(), kind, embedded));
    if !opts.targets_all_hosts {
        header = header.child(
            control(
                ui,
                "snippet-target-hosts".into(),
                m.text("snippets.targets.selectHosts").into(),
                Some(IconName::Server),
                false,
                open(TargetKind::Hosts),
                callback.clone(),
                cx,
            )
            .height(px(24.))
            .gap_px(px(4.))
            .icon_size(px(12.))
            .font_size(px(if embedded { 11. } else { 12. }))
            .text_colors(ui.primary, ui.primary),
        );
        if item.kind.is_automation_script() {
            header = header.child(
                control(
                    ui,
                    "snippet-target-groups".into(),
                    m.text("snippets.targets.selectGroups").into(),
                    Some(IconName::FolderTree),
                    false,
                    open(TargetKind::Groups),
                    callback.clone(),
                    cx,
                )
                .height(px(24.))
                .gap_px(px(4.))
                .icon_size(px(12.))
                .font_size(px(if embedded { 11. } else { 12. }))
                .text_colors(ui.primary, ui.primary),
            );
        }
    }
    header = header.child(
        control(
            ui,
            "snippets-aside-all-hosts".into(),
            m.text("snippets.targets.allHostsShort").into(),
            None,
            opts.targets_all_hosts,
            SnippetsAction::ToggleTargetsAllHosts(item.id.clone()),
            callback.clone(),
            cx,
        )
        .height(px(24.))
        .font_size(px(if embedded { 11. } else { 12. }))
        .text_colors(
            if opts.targets_all_hosts {
                ui.foreground
            } else {
                ui.muted_foreground
            },
            ui.foreground,
        ),
    );
    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(if embedded { 8. } else { 12. }))
        .child(header);
    if item.kind.is_automation_script() && !opts.targets_all_hosts {
        body = body.child(
            div()
                .text_size(px(11.)).line_height(px(17.875))
                .text_color(ui.muted_foreground)
                .child(m.text("scripts.targets.hint")),
        );
    }
    if opts.targets_all_hosts {
        body = body.child(
            div()
                .text_size(px(if embedded { 10. } else { 11. }))
                .text_color(ui.muted_foreground)
                .child(m.text("snippets.targets.allHostsActive")),
        );
    } else {
        let mut chips = div()
            .flex()
            .gap(px(8.))
            .when(embedded, |d| d.flex_wrap())
            .when(!embedded, |d| d.flex_col());
        let group_paths = opts.target_groups.as_deref().unwrap_or_default();
        for path in group_paths
            .iter()
            .filter(|_| item.kind.is_automation_script())
        {
            chips = chips.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .items_center()
                    .px(px(if embedded { 8. } else { 12. }))
                    .py(px(if embedded { 6. } else { 8. }))
                    .text_size(px(if embedded { 12. } else { 14. }))
                    .font_weight(FontWeight::MEDIUM)
                    .rounded_md()
                    .bg(ui.primary.alpha(0.05))
                    .border_1()
                    .border_color(ui.border)
                    .child(
                        Icon::new(IconName::FolderTree)
                            .size(px(14.))
                            .text_color(ui.primary),
                    )
                    .child(div().min_w_0().truncate().child(path.clone())),
            );
        }
        let mut count = 0;
        for host in ungrouped
            .iter()
            .chain(groups.iter().flat_map(|g| g.hosts.iter()))
            .filter(|h| opts.target_ids.contains(&h.id))
        {
            count += 1;
            chips = chips.child(
                div()
                    .flex()
                    .gap(px(if embedded { 8. } else { 12. }))
                    .px(px(if embedded { 8. } else { 12. }))
                    .py(px(if embedded { 6. } else { 8. }))
                    .rounded(px(RADIUS_MD))
                    .items_center()
                    .border_1()
                    .bg(ui.background.alpha(0.60))
                    .border_color(ui.border.alpha(0.70))
                    .child(render_host_distro_badge_with_override(
                        Some(&host.distro),
                        Some(host.protocol.as_str()),
                        host.avatar,
                        if embedded {
                            AvatarSize::Sm
                        } else {
                            AvatarSize::Log
                        },
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(if embedded { 12. } else { 14. }))
                            .font_weight(if embedded {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::SEMIBOLD
                            })
                            .child(if host.label.trim().is_empty() {
                                host.hostname.clone()
                            } else {
                                host.label.clone()
                            }),
                    ),
            );
        }
        if count == 0 && group_paths.is_empty() && !embedded {
            chips = chips.child(
                control(
                    ui,
                    "snippet-target-add".into(),
                    m.text("snippets.targets.add").into(),
                    None,
                    false,
                    open(TargetKind::Hosts),
                    callback,
                    cx,
                )
                .variant(NcButtonVariant::Secondary)
                .size(NcButtonSize::Default)
                .full_width(),
            );
        }
        body = body.child(chips);
    }
    body.p(px(if embedded { 0. } else { 12. }))
        .rounded_md()
        .when(!embedded, |d| {
            d.rounded(px(10.))
                .bg(ui.card)
                .border_1()
                .border_color(ui.border.alpha(0.8))
                .shadow_sm()
        })
        .into_any_element()
}

pub(crate) fn render_target_picker<V: 'static>(
    input_owner: WindowId,
    aside_width: f32,
    ui: &UiTokens,
    state: &SnippetsState,
    custom_groups: &[String],
    groups: &[HostGroup],
    ungrouped: &[HostEntry],
    callback: impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Option<AnyElement> {
    let p = state.target_picker.as_ref()?;
    let opts = state.editing_options(&p.id);
    Some(host_picker::render_with_snippet_width(
        input_owner,
        Some(aside_width),
        p,
        state.target_picker_revision,
        opts.map(|o| o.target_ids.as_slice()).unwrap_or_default(),
        opts.and_then(|o| o.target_groups.as_deref())
            .unwrap_or_default(),
        custom_groups,
        groups,
        ungrouped,
        ui,
        move |v, action, w, cx| callback(v, SnippetsAction::Target(action), w, cx),
        cx,
    ))
}
