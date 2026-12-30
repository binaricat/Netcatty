//! Vault tree dragging: a note takes the destination folder, while moving a
//! folder rewrites its descendants as a unit and preserves the selected note.
use super::*;
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeItem {
    Note(String),
    Folder(String),
    Root,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropAt {
    Before,
    Inside,
    After,
}

#[derive(Clone)]
struct Drag {
    source: TreeItem,
    title: String,
    position: Rc<Cell<DropAt>>,
    ui: UiTokens,
}
impl Render for Drag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded_md()
            .px_3()
            .py_1()
            .shadow_md()
            .bg(self.ui.background)
            .text_color(self.ui.foreground)
            .text_size(px(14.))
            .child(self.title.clone())
    }
}

// Match vaultReorderDrag.ts. Only folder-to-folder drops have an inside
// region between the two inclusive reorder edges.
fn drop_at(folder: bool, source: &TreeItem, y: f32, height: f32) -> DropAt {
    if folder {
        if matches!(source, TreeItem::Note(_)) {
            return DropAt::Inside;
        }
        let edge = (height * 0.28).clamp(8., 14.);
        if y <= edge {
            DropAt::Before
        } else if y >= height - edge {
            DropAt::After
        } else {
            DropAt::Inside
        }
    } else if y < height / 2. {
        DropAt::Before
    } else {
        DropAt::After
    }
}

fn valid_drop(source: &TreeItem, target: &TreeItem) -> bool {
    match (source, target) {
        (TreeItem::Folder(_), TreeItem::Note(_)) => false,
        (TreeItem::Folder(path), TreeItem::Folder(to)) => {
            !netcatty_domain::models::is_note_group_inside(Some(to), path)
        }
        _ => source != target,
    }
}

pub(super) fn row(
    el: Stateful<Div>,
    item: TreeItem,
    title: String,
    dispatch: NotesActionCallback,
    ui: UiTokens,
) -> Stateful<Div> {
    let target = item.clone();
    let color = ui.primary;
    let folder = matches!(&target, TreeItem::Folder(_));
    let indicator = target.clone();
    let bounds = Rc::new(Cell::new(None));
    let measured = bounds.clone();
    el.child(gpui_kit::canvas(
        move |b, _, _| measured.set(Some(b)),
        |_, _, _, _| {},
    ).absolute().inset_0().size_full())
    .on_drag(
        Drag {
            source: item,
            title,
            position: Rc::new(Cell::new(DropAt::Inside)),
            ui,
        },
        |drag, _, _, cx| cx.new(|_| drag.clone()),
    )
    .on_drag_move::<Drag>(move |event, _, cx| {
        let pt = event.event.position;
        if !event.bounds.contains(&pt) {
            return;
        }
        let drag = event.drag(cx);
        let y = (pt.y - event.bounds.top()).as_f32();
        drag.position.set(drop_at(folder, &drag.source, y, event.bounds.size.height.as_f32()));
    })
    .drag_over::<Drag>(move |el, drag, _, _| {
        if !valid_drop(&drag.source, &indicator) {
            return el;
        }
        match drag.position.get() {
            DropAt::Inside => el.bg(color.alpha(0.14)),
            DropAt::Before => el.border_t_2().border_color(color),
            DropAt::After => el.border_b_2().border_color(color),
        }
    })
    .on_drop(move |drag: &Drag, w, cx| {
        cx.stop_propagation();
        if valid_drop(&drag.source, &target) {
            // Release may occur on a different edge than the last pointer move.
            let position = bounds.get().map_or_else(|| drag.position.get(), |rect| {
                let y = (w.mouse_position().y - rect.top()).as_f32();
                drop_at(folder, &drag.source, y, rect.size.height.as_f32())
            });
            dispatch(
                NotesAction::MoveTreeItem(drag.source.clone(), target.clone(), position),
                w,
                cx,
            );
        }
    })
}
pub(super) fn root(el: Stateful<Div>, dispatch: NotesActionCallback) -> Stateful<Div> {
    el.on_drop(move |drag: &Drag, w, cx| {
        cx.stop_propagation();
        dispatch(
            NotesAction::MoveTreeItem(drag.source.clone(), TreeItem::Root, DropAt::Inside),
            w,
            cx,
        );
    })
}

impl NotesState {
    pub(super) fn move_tree_item(&mut self, source: TreeItem, target: TreeItem, at: DropAt) {
        if source == target {
            return;
        }
        let known = self.all_group_names();
        let parent = match &target {
            TreeItem::Root => String::new(),
            TreeItem::Folder(path) if known.contains(path) => path.clone(),
            TreeItem::Folder(_) => return,
            TreeItem::Note(id) => {
                let Some(row) = self.notes.iter().find(|n| &n.id == id) else {
                    return;
                };
                row.group.clone()
            }
        };
        match source {
            TreeItem::Note(id) => {
                let Some(index) = self.notes.iter().position(|n| n.id == id) else {
                    return;
                };
                if !matches!(target, TreeItem::Note(_)) && self.notes[index].group == parent {
                    return;
                }
                // Moving a note never creates explicit folders from inferred paths.
                self.folder_remap = None;
                self.notes[index].group = parent.clone();
                self.notes[index].updated_label = "Just now".into();
                if let TreeItem::Note(target) = target {
                    let mut moved = self.notes.remove(index);
                    moved.reordered_at = Some(chrono::Utc::now().timestamp_millis());
                    let index = self.notes.iter().position(|n| n.id == target).unwrap();
                    self.notes
                        .insert(index + usize::from(at == DropAt::After), moved);
                }
                self.expanded_groups
                    .extend(netcatty_domain::models::ancestor_note_group_paths(&parent));
            }
            TreeItem::Folder(path) => {
                if !known.contains(&path)
                    || matches!(&target, TreeItem::Note(_))
                    || netcatty_domain::models::is_note_group_inside(Some(&parent), &path)
                {
                    return;
                }
                let reorder = at != DropAt::Inside;
                let destination = if reorder {
                    get_note_group_parent_path(&parent)
                } else {
                    Some(parent.clone())
                };
                let leaf = path.rsplit('/').next().unwrap();
                let base = join_note_group_path(destination.as_deref(), leaf);
                let next = if path == base {
                    if !reorder {
                        return;
                    }
                    path.clone()
                } else {
                    let Some(candidate) = (1..1000)
                        .map(|n| {
                            if n == 1 {
                                base.clone()
                            } else {
                                format!("{base} {n}")
                            }
                        })
                        .find(|candidate| !known.contains(candidate))
                    else {
                        return;
                    };
                    candidate
                };
                if path != next {
                    self.remap_folder(path, next.clone());
                }
                if reorder {
                    use netcatty_domain::models::ancestor_note_group_paths;
                    // Persist the two paths required to place the siblings. Other
                    // inferred folders continue to follow their notes.
                    let explicit = std::mem::take(&mut self.groups);
                    let mut groups = normalize_note_groups(explicit.into_iter()
                        .chain(ancestor_note_group_paths(&next))
                        .chain(ancestor_note_group_paths(&parent)));
                    groups.retain(|group| group != &next);
                    if let Some(index) = groups.iter().position(|g| g == &parent) {
                        groups.insert(index + usize::from(at == DropAt::After), next);
                    }
                    self.groups = groups;
                }
            }
            TreeItem::Root => return,
        }
        self.group_menu = None;
        self.row_menu_note_id = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn notes_drag_folder_collision_remaps_descendants_and_prevents_cycles() {
        let mut s = NotesState::default();
        s.groups = ["Lab", "Lab/One", "Lab/One/Sub", "Team", "Team/One"]
            .map(String::from)
            .into();
        s.selected_group = Some("Lab/One/Sub".into());
        let folder = |path: &str| TreeItem::Folder(path.into());
        s.move_tree_item(folder("Lab/One"), folder("Team"), DropAt::Inside);
        assert!(s.groups.iter().any(|g| g == "Team/One 2/Sub"));
        assert_eq!(s.selected_group.as_deref(), Some("Team/One 2/Sub"));
        let old = s.groups.clone();
        s.move_tree_item(folder("Team"), folder("Team/One 2"), DropAt::Inside);
        assert_eq!(s.groups, old);
        s.move_tree_item(folder("Team"), folder("Lab"), DropAt::Before);
        assert_eq!(s.groups[0], "Team");
        s.move_tree_item(folder("Team"), folder("Lab"), DropAt::After);
        assert_eq!(s.all_group_names()[0], "Lab");
    }

    #[::core::prelude::v1::test]
    fn notes_drag_folder_edges_and_inferred_siblings_match_vault_order() {
        let folder = TreeItem::Folder("Alpha".into());
        let note = TreeItem::Note("n".into());
        for (y, expected) in [
            (7., DropAt::Before), (8., DropAt::Before), (9., DropAt::Inside),
            (19., DropAt::Inside), (20., DropAt::After), (21., DropAt::After),
        ] {
            assert_eq!(drop_at(true, &folder, y, 28.), expected);
            assert_eq!(drop_at(true, &note, y, 28.), DropAt::Inside);
        }
        assert!(!valid_drop(&folder, &note));
        assert!(!valid_drop(&folder, &TreeItem::Folder("Alpha/Sub".into())));
        let mut state = NotesState::default();
        state.groups = ["Beta/Child", "Zulu", "Beta", "Lab/A", "Gamma/B"].map(String::from).into();
        let roots = |s: &NotesState| s.all_group_names().into_iter()
            .filter(|path| !path.contains('/')).collect::<Vec<_>>();
        assert_eq!(roots(&state), ["Zulu", "Beta", "Gamma", "Lab"]);
        state.move_tree_item(TreeItem::Folder("Beta".into()), TreeItem::Folder("Zulu".into()), DropAt::Before);
        assert_eq!(roots(&state), ["Beta", "Zulu", "Gamma", "Lab"]);
        assert_eq!(state.groups, ["Beta/Child", "Beta", "Zulu", "Lab/A", "Gamma/B"]);
    }
}
