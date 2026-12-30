//! Windows Explorer integration. The command line and the already-open application's
//! inbox both use the same local-terminal launch path, including App Lock.
#[cfg(windows)]
mod inbox;
mod menu;
#[cfg(windows)]
mod registry;
pub(crate) mod requests;

#[cfg(windows)]
use crate::shell::NetcattyShell;
#[cfg(windows)]
use gpui_kit::Entity;
use gpui_kit::{App, Global};
use std::path::PathBuf;

struct Menu {
    enabled: bool,
    root: PathBuf,
    exe: String,
    registry: Box<dyn menu::Registry>,
}
impl Global for Menu {}

pub(crate) fn enabled(cx: &App) -> Option<bool> {
    cx.try_global::<Menu>().map(|m| m.enabled)
}

pub(crate) fn toggle(cx: &mut App) {
    let state = cx.global_mut::<Menu>();
    match menu::reconcile(
        state.registry.as_mut(),
        &state.root,
        &state.exe,
        Some(!state.enabled),
    ) {
        Ok(enabled) => state.enabled = enabled,
        Err(error) => {
            state.enabled = menu::current(state.registry.as_ref()).unwrap_or(state.enabled);
            crate::chrome::overlays::toast_error(error, Some("Windows Explorer".into()));
        }
    }
}

fn initialize_menu(
    mut registry: Box<dyn menu::Registry>,
    root: PathBuf,
    exe: String,
    cx: &mut App,
) {
    let enabled = menu::reconcile(registry.as_mut(), &root, &exe, None).unwrap_or_else(|e| {
        eprintln!("Windows Explorer: {e}");
        menu::current(registry.as_ref()).unwrap_or(false)
    });
    cx.set_global(Menu {
        enabled,
        root,
        exe,
        registry,
    });
}

#[cfg(windows)]
pub(crate) struct Launch {
    inbox: async_channel::Receiver<inbox::Batch>,
}

#[cfg(windows)]
pub(crate) fn start() -> Option<Launch> {
    use std::hash::{Hash, Hasher};
    if cfg!(test) || std::env::var_os("NETCATTY_UI_TEST_PROFILE").is_some() {
        return None;
    }
    // Match startup_intents: preserve argv[0] and never repair a credential.
    let argv = std::env::args_os()
        .map(|v| v.into_string())
        .collect::<Result<Vec<_>, _>>()
        .unwrap_or_default();
    let mut id = std::collections::hash_map::DefaultHasher::new();
    netcatty_domain::profile_directory::profile_directory().hash(&mut id);
    // Use the current user's local data, even when the profile itself lives on removable media.
    let directory = dirs::data_local_dir()?
        .join("netcatty-gpui")
        .join(format!("explorer-{:016x}", id.finish()));
    let inbox = match inbox::start(
        &directory,
        &argv,
        &std::env::current_dir().unwrap_or_default(),
    ) {
        Ok(None) => std::process::exit(0),
        Ok(Some(owner)) => owner,
        Err(_) => {
            // Never open a second writer or retry a possibly accepted launch.
            eprintln!("Windows launch forwarding failed");
            std::process::exit(1);
        }
    };
    Some(Launch { inbox })
}

#[cfg(windows)]
impl Launch {
    #[cfg(windows)]
    pub(crate) fn init(&self, cx: &mut App) {
        let Some(root) = netcatty_domain::profile_directory::profile_directory() else {
            return;
        };
        let exe = std::env::var("PORTABLE_EXECUTABLE_FILE")
            .ok()
            .filter(|s| std::path::Path::new(s.trim()).is_absolute())
            .or_else(|| {
                std::env::current_exe()
                    .ok()?
                    .into_os_string()
                    .into_string()
                    .ok()
            });
        if let Some(exe) = exe {
            initialize_menu(
                Box::new(registry::ExplorerRegistry),
                root,
                exe.trim().to_owned(),
                cx,
            );
        }
    }

    #[cfg(windows)]
    pub(crate) fn has_startup_requests(&self) -> bool {
        !self.inbox.is_empty()
    }

    pub(crate) fn listen(self, owner: &Entity<NetcattyShell>, cx: &mut App) {
        let owner = owner.downgrade();
        cx.spawn(async move |cx| {
            while let Ok(inbox::Batch { requests, intents }) = self.inbox.recv().await {
                cx.update(crate::shell::tray::show_main);
                if !intents.is_empty()
                    && owner
                        .update(cx, |shell, cx| shell.enqueue_launch_intents(intents, cx))
                        .is_err()
                {
                    return;
                }
                if requests.is_empty() {
                    continue;
                }
                loop {
                    match owner.update(cx, |shell, cx| shell.open_explorer_requests(&requests, cx))
                    {
                        Ok(true) => break,
                        Err(_) => return,
                        Ok(false) => {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(200))
                                .await
                        }
                    }
                }
            }
        })
        .detach();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn test_menu(root: &std::path::Path, cx: &mut App) {
    #[derive(Default)]
    struct Memory(menu::Pair);
    impl menu::Registry for Memory {
        fn read(&self, machine: bool) -> Result<menu::Pair, String> {
            Ok(if machine {
                [None, None]
            } else {
                self.0.clone()
            })
        }
        fn write_user(&mut self, _: &menu::Pair, next: &menu::Pair) -> Result<(), String> {
            self.0 = next.clone();
            Ok(())
        }
    }
    initialize_menu(
        Box::<Memory>::default(),
        root.to_owned(),
        r"C:\Fixture\Netcatty.exe".into(),
        cx,
    );
}
