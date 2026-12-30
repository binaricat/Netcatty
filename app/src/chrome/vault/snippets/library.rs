use super::*;

impl SnippetsSortMode {
    pub(super) fn icon(self) -> IconName {
        match self {
            Self::Manual => IconName::GripVertical,
            Self::Az => IconName::ArrowDownAZ,
            Self::Za => IconName::ArrowUpZA,
            Self::Newest => IconName::Calendar,
            Self::Oldest => IconName::CalendarClock,
            Self::Group => IconName::FolderTree,
        }
    }
}

pub(super) fn menu<V: 'static>(
    menu: LibraryMenu,
    state: &SnippetsState,
    ui: &UiTokens,
    action: impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> NcPopover {
    let messages = Messages::current(cx);
    let view = menu == LibraryMenu::View;
    let options = if view {
        [
            (
                SnippetsViewMode::Grid,
                "snippets.view.grid",
                IconName::LayoutGrid,
            ),
            (SnippetsViewMode::List, "snippets.view.list", IconName::List),
        ]
        .into_iter()
        .map(|(mode, key, icon)| {
            (
                key,
                icon,
                mode == state.view_mode,
                SnippetsAction::SelectView(mode),
            )
        })
        .collect::<Vec<_>>()
    } else {
        use SnippetsSortMode::*;
        [
            (Manual, "sort.manual"),
            (Az, "sort.az"),
            (Za, "sort.za"),
            (Newest, "sort.newest"),
            (Oldest, "sort.oldest"),
            (Group, "sort.group"),
        ]
        .into_iter()
        .map(|(mode, key)| {
            (
                key,
                mode.icon(),
                mode == state.sort_mode,
                SnippetsAction::SelectSort(mode),
            )
        })
        .collect()
    };
    let choices = options
        .into_iter()
        .map(|(key, icon, selected, pick)| {
            let cb = action.clone();
            NcButton::new(SharedString::from(format!("snippet-choice-{key}")), ui)
                .variant(NcButtonVariant::Ghost)
                .full_width()
                .active(selected)
                .icon(icon)
                .label(messages.text(key))
                .when(selected && !view, |b| b.trailing_icon(IconName::Check))
                .on_click(cx.listener(move |v, _, w, cx| cb(v, pick.clone(), w, cx)))
                .into_any_element()
        })
        .collect::<Vec<_>>();
    NcPopover::new("snippets-list-menu", ui)
        .width(if view { 144. } else { 176. })
        .children(choices)
}
