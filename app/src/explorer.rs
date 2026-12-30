//! Windows Explorer integration. The command line and the already-open application's
//! inbox both use the same local-terminal launch path, including App Lock.
mod inbox;
mod launch_intents;
mod menu;
#[cfg(windows)]
mod registry;
pub(crate) mod requests;

#[cfg(windows)]
use crate::shell::NetcattyShell;
#[cfg(windows)]
use gpui_kit::Entity;
use gpui_kit::{App, Global};
#[cfg(windows)]
use requests::Request;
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
    first: Vec<Request>,
    inbox: Option<inbox::Inbox>,
    intents: async_channel::Receiver<Vec<netcatty_domain::launch_args::LaunchIntent>>,
}

#[cfg(windows)]
pub(crate) fn start() -> Option<Launch> {
    use std::hash::{Hash, Hasher};
    if cfg!(test) || std::env::var_os("NETCATTY_UI_TEST_PROFILE").is_some() {
        return None;
    }
    let args = std::env::args_os()
        .skip(1)
        .map(|v| v.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    let first = requests::parse(&args, &std::env::current_dir().unwrap_or_default());
    let mut id = std::collections::hash_map::DefaultHasher::new();
    netcatty_domain::profile_directory::profile_directory().hash(&mut id);
    let profile = id.finish();
    // Use the current user's local data, even when the profile itself lives on removable media.
    let directory = dirs::data_local_dir()?
        .join("netcatty-gpui")
        .join(format!("explorer-{profile:016x}"));
    let inbox = match inbox::Inbox::start(&directory, first.clone()) {
        Ok(None) => {
            // Never send these through Inbox: URLs and CLI passwords must stay
            // in memory. Match cold-start parsing, including invalid Unicode.
            let intents = std::env::args_os()
                .map(|arg| arg.into_string())
                .collect::<Result<Vec<_>, _>>()
                .map(|args| netcatty_domain::launch_args::collect_launch_intents(&args))
                .unwrap_or_default();
            if !intents.is_empty() {
                if let Err(error) = launch_intents::forward(profile, &intents) {
                    eprintln!("Launch intent forwarding failed: {error}");
                    std::process::exit(1);
                }
            }
            std::process::exit(0)
        }
        Ok(owner) => owner,
        Err(error) => {
            eprintln!("Explorer request forwarding failed: {error}");
            None
        }
    };
    let server = launch_intents::Server::bind(profile).unwrap_or_else(|error| {
        eprintln!("Launch intent listener failed: {error}");
        std::process::exit(1);
    });
    let (send, intents) = async_channel::bounded(32);
    std::thread::spawn(move || {
        if let Err(error) = server.listen(send) {
            eprintln!("Launch intent listener failed: {error}");
        }
    });
    // Primary launch intents are consumed only by deep_link::startup_intents().
    Some(Launch {
        first,
        inbox,
        intents,
    })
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
        !self.first.is_empty() || !self.intents.is_empty()
    }

    pub(crate) fn listen(self, owner: &Entity<NetcattyShell>, cx: &mut App) {
        let intent_owner = owner.downgrade();
        let intents = self.intents;
        cx.spawn(async move |cx| {
            while let Ok(intents) = intents.recv().await {
                cx.update(crate::shell::tray::show_main);
                if intent_owner
                    .update(cx, |shell, cx| shell.enqueue_launch_intents(intents, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let (tx, rx) = async_channel::bounded(32);
        if !self.first.is_empty() {
            let _ = tx.try_send(self.first);
        }
        #[cfg(windows)]
        if let Some(inbox) = self.inbox {
            std::thread::spawn(move || {
                if let Err(e) = inbox.listen(|batch| tx.send_blocking(batch).is_ok()) {
                    eprintln!("Watch Explorer requests: {e}");
                }
            });
        }
        let owner = owner.downgrade();
        cx.spawn(async move |cx| {
            while let Ok(requests) = rx.recv().await {
                cx.update(crate::shell::tray::show_main);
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
