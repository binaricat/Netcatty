//! Cmd+Q queries all live content windows after the editor guard. No source
//! is closed until every owner has accepted the same application quit attempt.
use super::*;

#[derive(Default)]
struct TransferQuit(Option<Attempt>);
impl Global for TransferQuit {}

struct Attempt {
    owners: HashMap<u64, WeakEntity<NetcattyShell>>,
    waiting: HashSet<u64>,
    roots: HashSet<(u64, String)>,
    finish: fn(&mut App),
}

pub(super) fn content_windows(cx: &mut App) -> Option<Vec<(AnyWindowHandle, Entity<NetcattyShell>)>> {
    let mut owners = Vec::new();
    for handle in cx.windows() {
        let shell = handle
            .update(cx, |_, w, cx| {
                w.root::<gpui_kit::base::Root>()
                    .flatten()?
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<NetcattyShell>()
                    .ok()
            })
            .ok()?;
        if let Some(shell) = shell {
            owners.push((handle, shell));
        }
    }
    Some(owners)
}

pub(in crate::shell) fn ready(cx: &mut App, finish: fn(&mut App)) -> bool {
    if cx
        .try_global::<TransferQuit>()
        .is_some_and(|g| g.0.is_some())
    {
        return false;
    }
    let Some(windows) = content_windows(cx) else {
        return false;
    };
    let mut attempt = Attempt {
        owners: HashMap::new(),
        waiting: HashSet::new(),
        roots: HashSet::new(),
        finish,
    };
    for (_, entity) in &windows {
        let shell = entity.read(cx);
        if shell.sftp_state.close_pause.is_some() || shell.editor_blocks_close() {
            return false;
        }
        if shell.sftp_state.active_transfers_count() == 0 {
            continue;
        }
        if shell.app_locked {
            return false;
        }
        let id = entity.entity_id().as_u64();
        attempt
            .roots
            .extend(shell.owned_transfer_roots().map(|t| (id, t.to_owned())));
        attempt.owners.insert(id, entity.downgrade());
        attempt.waiting.insert(id);
    }
    if attempt.waiting.is_empty() {
        return true;
    }
    cx.set_global(TransferQuit(Some(attempt)));
    for (handle, entity) in windows {
        if entity.read(cx).sftp_state.active_transfers_count() == 0 {
            continue;
        }
        if cx.has_global::<Tray>() {
            let _ = handle.update(cx, |_, w, cx| focus_window(w, cx));
        }
        entity.update(cx, |shell, cx| shell.prompt_transfer_close(cx));
    }
    false
}

fn restore(attempt: Attempt, cx: &mut App) {
    for owner in attempt.owners.into_values() {
        let _ = owner.update(cx, |shell, cx| shell.cancel_transfer_close(cx));
    }
}

pub(in crate::shell) fn cancel(cx: &mut Context<NetcattyShell>) {
    let me = cx.entity_id().as_u64();
    if cx
        .try_global::<TransferQuit>()
        .and_then(|g| g.0.as_ref())
        .is_some_and(|q| q.owners.contains_key(&me))
    {
        let attempt = cx.global_mut::<TransferQuit>().0.take().unwrap();
        cx.defer(move |cx| restore(attempt, cx));
    }
}

pub(in crate::shell) fn accept(cx: &mut Context<NetcattyShell>) -> bool {
    if !cx.has_global::<TransferQuit>() {
        return false;
    }
    let me = cx.entity_id().as_u64();
    let Some(quit) = cx.global_mut::<TransferQuit>().0.as_mut() else {
        return false;
    };
    if !quit.waiting.remove(&me) {
        return quit.owners.contains_key(&me);
    }
    if quit.waiting.is_empty() {
        cx.defer(|cx| {
            let Some(quit) = cx.global_mut::<TransferQuit>().0.take() else {
                return;
            };
            let Some(windows) = content_windows(cx) else {
                return restore(quit, cx);
            };
            // A save, a newly started transfer or a closed owner invalidates
            // this approval. Never interrupt work omitted from the prompt.
            let changed = windows.iter().any(|(_, entity)| {
                let shell = entity.read(cx);
                let id = entity.entity_id().as_u64();
                shell.editor_blocks_close()
                    || (quit.owners.contains_key(&id)
                        && (shell.app_locked || shell.sftp_state.close_pause.is_none()))
                    || shell.owned_transfer_roots().any(|task| !quit.roots.contains(&(id, task.to_owned())))
            }) || quit.owners.keys().any(|id| {
                !windows
                    .iter()
                    .any(|(_, entity)| entity.entity_id().as_u64() == *id)
            });
            if changed {
                return restore(quit, cx);
            }
            for (_, entity) in windows {
                entity.update(cx, |shell, _| {
                    shell.sftp_state.close_pause = None;
                    shell.sftp_controller.interrupt_window_transfers();
                });
            }
            (quit.finish)(cx);
        });
    }
    true
}

pub(super) fn from_tray(cx: &mut App) {
    if !any_window_has_unsaved_editors(cx) && ready(cx, |cx| cx.quit()) {
        cx.quit();
    }
}

#[cfg(target_os = "macos")]
pub(super) fn mac_ready(cx: &mut App) -> bool {
    editor_quit::can_quit(cx)
        && ready(cx, |cx| {
            cx.spawn(async move |_| editor_quit::finish()).detach();
        })
}
