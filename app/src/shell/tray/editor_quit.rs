//! AppKit asks before GPUI's non-cancellable `on_app_quit` observers run.
use super::*;
use crate::chrome::editor::{CodeEditorState, EditorTabPlacement, PendingCloseTarget};
#[cfg(not(test))]
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2_app_kit::NSApplication;
#[cfg(not(test))]
use objc2_app_kit::NSApplicationTerminateReply as Reply;
use objc2_foundation::MainThreadMarker;
use std::cell::Cell;
#[cfg(not(test))]
use std::cell::OnceCell;

thread_local! {
    #[cfg(not(test))]
    static REQUESTS: OnceCell<async_channel::Sender<TrayEvent>> = const { OnceCell::new() };
    static APPROVED: Cell<bool> = const { Cell::new(false) };
}

// Do not re-enter GPUI while AppKit is delivering a native window event.
#[cfg(not(test))]
fn enqueue(event: TrayEvent) {
    REQUESTS.with(|slot| {
        if let Some(events) = slot.get() {
            let _ = events.try_send(event);
        }
    });
}

#[cfg(not(test))]
extern "C-unwind" fn reopen(_: &AnyObject, _: Sel, _: &NSApplication, _: Bool) -> Bool {
    enqueue(TrayEvent::Main);
    Bool::YES
}

#[cfg(not(test))]
extern "C-unwind" fn did_hide(_: &AnyObject, _: Sel, _: &objc2_foundation::NSNotification) {
    enqueue(TrayEvent::Hidden);
}

#[cfg(not(test))]
extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: &NSApplication) -> Reply {
    if APPROVED.replace(false) {
        return Reply::TerminateNow;
    }
    enqueue(TrayEvent::Quit);
    Reply::TerminateCancel
}

#[cfg(not(test))]
pub(super) fn install(events: async_channel::Sender<TrayEvent>) {
    let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
    let delegate = app.delegate().expect("GPUI application delegate");
    let class = AnyClass::get(c"GPUIApplicationDelegate").expect("GPUI delegate class");
    let selector = objc2::sel!(applicationShouldTerminate:);
    REQUESTS.with(|slot| assert!(slot.set(events).is_ok()));
    // GPUI 0.3.15 implements only applicationWillTerminate:. Add the optional
    // NSUInteger(id, SEL, NSApplication *) method without replacing any IMP.
    let added = unsafe {
        let callback = should_terminate as extern "C-unwind" fn(&AnyObject, Sel, &NSApplication) -> Reply;
        objc2::ffi::class_addMethod(
            std::ptr::from_ref(class).cast_mut(), selector,
            std::mem::transmute::<_, Imp>(callback), c"Q@:@".as_ptr(),
        )
    };
    assert!(added.as_bool(), "GPUI already owns applicationShouldTerminate:");
    // GPUI 0.3.15 skips its reopen callback whenever *any* window is visible.
    // Own the same delegate method for both cases, including an open tray panel.
    // Both callbacks have the exact AppKit signatures and live for the process.
    let method = class.instance_method(objc2::sel!(applicationShouldHandleReopen:hasVisibleWindows:))
        .expect("GPUI reopen delegate");
    unsafe {
        let callback = reopen as extern "C-unwind" fn(&AnyObject, Sel, &NSApplication, Bool) -> Bool;
        method.set_implementation(std::mem::transmute::<_, Imp>(callback));
        let hide = did_hide as extern "C-unwind" fn(&AnyObject, Sel, &objc2_foundation::NSNotification);
        let added = objc2::ffi::class_addMethod(
            std::ptr::from_ref(class).cast_mut(), objc2::sel!(applicationDidHide:),
            std::mem::transmute::<_, Imp>(hide), c"v@:@".as_ptr(),
        );
        assert!(added.as_bool(), "GPUI already owns applicationDidHide:");
    }
    // Refresh AppKit's cached optional delegate selectors.
    app.setDelegate(None);
    app.setDelegate(Some(&delegate));
}

pub(super) fn finish() {
    // Only this synchronous call may bypass the guard, never a later request.
    let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
    APPROVED.set(true);
    app.terminate(None);
    APPROVED.set(false);
}

enum Draft {
    Modal(uuid::Uuid),
    Tab(String),
}

impl Draft {
    fn first(state: &CodeEditorState) -> Option<Self> {
        if let Some(m) = state.modal.as_ref().filter(|m| m.is_dirty()) {
            return Some(Self::Modal(m.instance_id));
        }
        state.tabs.iter().find(|t| t.is_dirty()).map(|t| Self::Tab(t.id.clone()))
    }

    // Only removal by the existing close workflow counts as consent. A retained
    // document after Cancel, failed save or an intervening edit cancels quitting.
    fn closed(&self, state: &CodeEditorState) -> Option<bool> {
        // A prompt in the other window cannot answer this quit attempt.
        // In particular it must not keep the observer alive after Cancel.
        if state.has_unsaved_prompt() {
            let pending = [&state.unsaved_prompt, &state.detached_unsaved_prompt]
                .into_iter()
                .filter_map(|slot| slot.pending.as_ref())
                .any(|prompt| match self {
                    Self::Modal(_) => prompt.target == PendingCloseTarget::Modal,
                    Self::Tab(id) => prompt.target.current_tab_id() == Some(id.as_str()),
                });
            return if pending { None } else { Some(false) };
        }
        let saving = match self {
            Self::Modal(id) => state.modal.as_ref().filter(|m| m.instance_id == *id).map(|m| m.is_saving()),
            Self::Tab(id) => state.tabs.iter().find(|t| t.id == *id).map(|t| t.is_saving()),
        };
        match saving {
            Some(true) => None,
            Some(false) => Some(false),
            None => Some(true),
        }
    }
}

pub(super) fn can_quit(cx: &mut App) -> bool {
    if cx.global::<Tray>().editor_quit.is_some() {
        return false;
    }
    // Check every owner before changing any selection or opening a prompt.
    let Some(windows) = transfer_quit::content_windows(cx) else { return false };
    for (_, owner) in &windows {
        let shell = owner.read(cx);
        let state = &shell.editor_state;
        if state.has_unsaved_prompt()
            || state.modal.as_ref().is_some_and(|m| m.is_saving())
            || state.tabs.iter().any(|t| t.is_saving())
            || (shell.app_locked && state.has_unsaved_editors())
        {
            return false;
        }
    }
    for (handle, owner) in windows {
        let Some(draft) = Draft::first(&owner.read(cx).editor_state) else { continue };
        crate::chrome::overlays::toast_warning(
            Messages::current(cx).text("sftp.editor.quitBlockedByDirty"),
            Some("SFTP".into()),
        );
        owner.update(cx, |s, cx| {
            let mut focus = handle;
            match &draft {
                Draft::Modal(_) => { s.editor_state.request_close_modal(); }
                Draft::Tab(id) => {
                    if s.editor_state.tabs.iter().any(|t| &t.id == id && t.placement == EditorTabPlacement::Window) {
                        s.editor_state.active_detached_tab_id = Some(id.clone());
                        focus = s.editor_window.unwrap_or(handle);
                    } else {
                        s.editor_state.active_tab_id = Some(id.clone());
                        s.set_active_tab_id(format!("{EDITOR_TAB_ID_PREFIX}{id}"));
                    }
                    s.editor_state.request_close_tab(id);
                }
            }
            let _ = focus.update(cx, |_, w, cx| {
                focus_window(w, cx);
                // A failed Save and close can leave focus on the removed button.
                // Route the next Escape through the owning editor, even on retry.
                let key = match &draft {
                    Draft::Modal(id) => format!("modal-{id}"),
                    Draft::Tab(id) => id.clone(),
                };
                crate::chrome::editor::focus_document(&key, w, cx);
            });
            cx.notify();
        });
        let subscription = cx.observe(&owner, move |owner, cx| {
            let Some(closed) = draft.closed(&owner.read(cx).editor_state) else { return };
            let tray = cx.global_mut::<Tray>();
            tray.editor_quit = None;
            if closed {
                // Recheck all live owners, including windows opened during a save.
                let _ = tray.events.try_send(TrayEvent::Quit);
            }
        });
        cx.global_mut::<Tray>().editor_quit = Some(subscription);
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::editor::{UnsavedChoice, UnsavedPromptResolution};

    #[::core::prelude::v1::test]
    fn quit_waits_for_close_and_aborts_on_failed_or_outdated_save() {
        let mut state = CodeEditorState::default();
        state.open_modal("s", "owner", "host", "lab", "a.txt", "/a.txt", "original", None).unwrap();
        assert!(Draft::first(&state).is_none());
        state.modal.as_mut().unwrap().content = "draft".into();
        let draft = Draft::first(&state).unwrap();
        state.request_close_modal();
        assert_eq!(draft.closed(&state), None);
        state.resolve_unsaved_prompt(UnsavedChoice::Cancel);
        assert_eq!(draft.closed(&state), Some(false));

        for step in 0..3 {
            state.request_close_modal();
            let UnsavedPromptResolution::SavingBeforeClose { ticket } =
                state.resolve_unsaved_prompt(UnsavedChoice::Save) else { panic!("missing save") };
            assert_eq!(draft.closed(&state), None);
            if step == 0 {
                state.complete_modal_save_error(ticket.generation, "denied".into());
                assert_eq!(state.modal.as_ref().unwrap().content, "draft");
            } else {
                if step == 1 {
                    state.modal.as_mut().unwrap().content.push('!');
                }
                state.complete_modal_save_success(ticket.generation);
            }
            assert_eq!(draft.closed(&state), Some(step == 2));
        }
    }

    #[cfg(feature = "ui-tests")]
    #[::core::prelude::v1::test]
    fn quit_tracks_only_its_detached_prompt_and_respects_pending_main_close() {
        use crate::chrome::overlays::{ToastHub, ToastKind};
        use crate::shell::ui_test_support::{offline_window, wait};
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = offline_window(root.path());
        let main = ui.update(|window, _| window.window_handle());
        app.update(|cx| {
            super::super::install(main, shell.clone(), cx);
            assert!(can_quit(cx));
            shell.update(cx, |s, cx| {
                let state = &mut s.editor_state;
                state.open_modal("s", "owner", "host", "lab", "a", "/a", "a", None).unwrap();
                state.modal.as_mut().unwrap().content = "window draft".into();
                state.pop_out_modal().unwrap().unwrap();
                s.show_editor_window(cx);
            });
        });
        wait(&mut ui, "detached draft", |ui| {
            ui.read(|cx| shell.read(cx).editor_window.is_some())
        });
        app.update(|cx| {
            assert!(!can_quit(cx));
            assert!(cx.global::<Tray>().editor_quit.is_some());
            assert!(ToastHub::global().snapshot().iter().any(|t| {
                t.kind == ToastKind::Warning && t.title.as_deref() == Some("SFTP")
                    && t.message == Messages::current(cx).text("sftp.editor.quitBlockedByDirty")
            }));
        });
        // The user responds on a subsequent event, after GPUI installs the observer.
        app.update(|cx| {
            shell.update(cx, |s, cx| {
                let state = &mut s.editor_state;
                assert!(state.detached_unsaved_prompt.is_open());
                assert!(!state.unsaved_prompt.is_open());
                state.open_modal("s", "owner", "host", "lab", "b", "/b", "b", None).unwrap();
                state.modal.as_mut().unwrap().content = "main draft".into();
                state.request_close_modal();
                state.resolve_detached_unsaved_prompt(UnsavedChoice::Cancel);
                cx.notify();
            });
        });
        app.update(|cx| {
            assert!(cx.global::<Tray>().editor_quit.is_none());
            assert!(!can_quit(cx));
            shell.update(cx, |s, _| {
                let state = &mut s.editor_state;
                assert!(state.unsaved_prompt.is_open());
                assert!(!state.detached_unsaved_prompt.is_open());
                assert_eq!(state.active_detached_tab().unwrap().content, "window draft");
                state.resolve_unsaved_prompt(UnsavedChoice::Discard);
                let id = state.active_detached_tab().unwrap().id.clone();
                state.request_close_tab(&id);
            });
            assert!(!can_quit(cx));
            assert!(cx.global::<Tray>().editor_quit.is_none());
            shell.update(cx, |s, _| {
                s.editor_state.resolve_detached_unsaved_prompt(UnsavedChoice::Discard);
            });
            assert!(can_quit(cx));
        });
        app.quit();
    }
}
