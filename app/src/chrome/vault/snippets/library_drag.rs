use super::*;
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LibraryEntry {
    Item(String),
    Package(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    Before,
    After,
    Inside,
}

#[derive(Clone, Debug)]
pub struct LibraryMove {
    pub source: LibraryEntry,
    pub target: LibraryEntry,
    pub placement: Placement,
}

impl LibraryMove {
    pub(crate) fn apply(
        &self,
        snippets: &mut Vec<netcatty_domain::models::Snippet>,
        packages: &mut Vec<String>,
    ) -> bool {
        use LibraryEntry::*;
        let after = self.placement == Placement::After;
        if self.source == self.target {
            return false;
        }
        match (&self.source, &self.target) {
            (Item(source), Item(target)) => {
                let Some(from) = snippets.iter().find(|s| s.id == *source) else {
                    return false;
                };
                let Some(to) = snippets.iter().find(|s| s.id == *target) else {
                    return false;
                };
                if from.package.as_deref().unwrap_or_default()
                    != to.package.as_deref().unwrap_or_default()
                {
                    return false;
                }
                netcatty_domain::host_tree::order::sort_hosts_by_saved_order(
                    snippets,
                    |s| s.order,
                    |s| (&s.label, &s.id),
                );
                let old = snippets.iter().position(|s| s.id == *source).unwrap();
                let moved = snippets.remove(old);
                let index = snippets.iter().position(|s| s.id == *target).unwrap();
                snippets.insert(index + usize::from(after), moved);
                for (i, s) in snippets.iter_mut().enumerate() {
                    s.order = Some((i as i64 + 1) * 1000);
                }
            }
            (Item(source), Package(target)) => {
                let Some(snippet) = snippets.iter_mut().find(|s| s.id == *source) else {
                    return false;
                };
                snippet.package = Some(target.clone());
            }
            (Package(source), Package(target)) if self.placement == Placement::Inside => {
                let name = source.rsplit('/').next().unwrap_or_default();
                let path = format!("{target}/{name}");
                if name.is_empty()
                    || is_snippet_package_at_or_below(&path, source)
                    || packages
                        .iter()
                        .any(|p| is_snippet_package_at_or_below(p, &path))
                {
                    return false;
                }
                for pkg in packages {
                    *pkg = rewrite_snippet_package_path(pkg, source, &path);
                }
                for item in snippets {
                    if let Some(pkg) = &mut item.package {
                        *pkg = rewrite_snippet_package_path(pkg, source, &path);
                    }
                }
            }
            (Package(source), Package(target)) => {
                if source.rsplit_once('/').map(|p| p.0) != target.rsplit_once('/').map(|p| p.0) {
                    return false;
                }
                packages.retain(|p| p != source);
                let index = packages
                    .iter()
                    .position(|p| p == target)
                    .unwrap_or_else(|| {
                        packages.push(target.clone());
                        packages.len() - 1
                    });
                packages.insert(index + usize::from(after), source.clone());
            }
            _ => return false,
        }
        true
    }
}

#[derive(Clone)]
struct Drag {
    entry: LibraryEntry,
    label: String,
    placement: Rc<Cell<Placement>>,
    preview: Rc<std::cell::RefCell<Option<(LibraryEntry, Placement)>>>,
    ui: UiTokens,
}

struct Preview {
    label: String,
    ui: UiTokens,
    _escape: Subscription,
    _active: Rc<()>,
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded(px(6.))
            .px(px(10.))
            .py(px(6.))
            .bg(self.ui.background)
            .text_color(self.ui.foreground)
            .text_sm()
            .child(self.label.clone())
    }
}

pub(super) fn card<V: 'static>(
    motion: &motion::Motion,
    row: Stateful<Div>,
    entry: LibraryEntry,
    label: &str,
    grid: bool,
    ui: UiTokens,
    weak: &WeakEntity<V>,
    action: &(impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static),
) -> Stateful<Div> {
    let target = entry.clone();
    let action = action.clone();
    let weak = weak.clone();
    let package = matches!(entry, LibraryEntry::Package(_));
    let preview_target = entry.clone();
    let preview_owner = weak.clone();
    let preview_action = action.clone();
    let drag_motion = motion.clone();
    let preview_motion = motion.clone();
    row.relative().opacity(motion.opacity(&entry)).on_drag(
        Drag {
            entry,
            label: label.into(),
            placement: Rc::new(Cell::new(Placement::Before)),
            preview: Default::default(),
            ui,
        },
        move |drag, _, window, cx| {
            let window_id = window.window_handle();
            cx.new(|cx| Preview {
                _active: drag_motion.begin(drag.entry.clone()),
                label: drag.label.clone(),
                ui: drag.ui,
                _escape: cx.intercept_keystrokes(move |ev, w, cx| {
                    if ev.keystroke.key == "escape"
                        && w.window_handle() == window_id
                        && cx.stop_active_drag(w)
                    {
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                }),
            })
        },
    )
    .on_drag_move::<Drag>(move |ev, window, cx| {
        let pos = ev.event.position;
        let rect = ev.bounds;
        if !rect.contains(&pos) {
            preview_motion.target(&preview_target, None, window);
            return;
        }
        let drag = ev.drag(cx);
        let (d, length) = if grid {
            (f32::from(pos.x - rect.left()), f32::from(rect.size.width))
        } else {
            (f32::from(pos.y - rect.top()), f32::from(rect.size.height))
        };
        let edge = if grid {
            (length * 0.22).clamp(18., 36.)
        } else {
            (length * 0.28).clamp(8., 14.)
        };
        drag.placement.set(
            if package
                && (matches!(drag.entry, LibraryEntry::Item(_)) || (d > edge && d < length - edge))
            {
                Placement::Inside
            } else if d < length / 2. {
                Placement::Before
            } else {
                Placement::After
            },
        );
        // Electron applies grid reorders on hover. Folder moves and list
        // reorders remain drop-only, and repeated motion must not write twice.
        let placement = drag.placement.get();
        let allowed = drag.entry != preview_target && (package || matches!(drag.entry,LibraryEntry::Item(_)));
        preview_motion.target(&preview_target, (allowed && (!grid || placement == Placement::Inside)).then_some(placement), window);
        if !grid || placement == Placement::Inside || !allowed {
            return;
        }
        match (&drag.entry, &preview_target) {
            (LibraryEntry::Item(_), LibraryEntry::Item(_)) => {}
            (LibraryEntry::Package(a), LibraryEntry::Package(b))
                if a.rsplit_once('/').map(|p|p.0) == b.rsplit_once('/').map(|p|p.0) => {}
            _ => return,
        }
        let key = (preview_target.clone(), placement);
        if drag.preview.borrow().as_ref() == Some(&key) {
            return;
        }
        drag.preview.replace(Some(key));
        preview_motion.prepare(cx);
        let movement = LibraryMove {
            source: drag.entry.clone(),
            target: preview_target.clone(),
            placement,
        };
        let _ = preview_owner.update(cx, |v, cx| {
            preview_action(v, SnippetsAction::MoveEntry(movement), window, cx)
        });
    })
    .drag_over::<Drag>(|style, _, _, _| style)
    .on_drop(move |drag: &Drag, w, cx| {
        cx.stop_propagation();
        if drag.entry == target
            || (grid && drag.preview.borrow().as_ref() == Some(&(target.clone(), drag.placement.get())))
        {
            return;
        }
        let movement = LibraryMove {
            source: drag.entry.clone(),
            target: target.clone(),
            placement: drag.placement.get(),
        };
        let _ = weak.update(cx, |v, cx| {
            action(v, SnippetsAction::MoveEntry(movement), w, cx)
        });
    })
}
