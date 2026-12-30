//! Freedesktop StatusNotifierItem and DBusMenu, shared by KDE and AppIndicator hosts.
use ksni::{TrayMethods as _, menu::StandardItem};
use std::sync::{
    Arc, LazyLock,
    atomic::{AtomicU8, Ordering},
};
use tokio::sync::watch;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Choice {
    Main,
    Session(String, String),
    Forward(String, bool),
    Quit,
}

#[derive(Clone, PartialEq, Eq, Default)]
pub(super) struct Menu {
    pub sessions: Vec<(String, Choice)>,
    pub forwards: Vec<(String, Option<Choice>)>,
}

struct Service {
    menu: Menu,
    events: Box<dyn Fn(Choice) + Send>,
    online: Arc<AtomicU8>,
}

impl Service {
    fn row(label: String, action: Option<Choice>) -> ksni::MenuItem<Self> {
        StandardItem {
            label,
            enabled: action.is_some(),
            activate: Box::new(move |tray: &mut Self| {
                if let Some(action) = &action {
                    (tray.events)(action.clone());
                }
            }),
            ..Default::default()
        }
        .into()
    }
}

impl ksni::Tray for Service {
    const MENU_ON_ACTIVATE: bool = true;
    fn id(&self) -> String {
        "Netcatty".into()
    }
    fn title(&self) -> String {
        "Netcatty".into()
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: self.title(),
            ..Default::default()
        }
    }
    fn watcher_online(&self) {
        self.online.store(1, Ordering::Release);
    }
    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
        self.online.store(2, Ordering::Release);
        true
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        static ICONS: LazyLock<Vec<ksni::Icon>> = LazyLock::new(|| {
            [
                include_bytes!("../../../assets/tray/tray-icon.png").as_slice(),
                include_bytes!("../../../assets/tray/tray-icon@2x.png").as_slice(),
            ]
            .into_iter()
            .map(|bytes| {
                let image = image::load_from_memory(bytes)
                    .expect("bundled colored tray icon")
                    .into_rgba8();
                let (width, height) = image.dimensions();
                let mut data = image.into_raw();
                for pixel in data.chunks_exact_mut(4) {
                    pixel.rotate_right(1);
                }
                ksni::Icon {
                    width: width as i32,
                    height: height as i32,
                    data,
                }
            })
            .collect()
        });
        ICONS.clone()
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::MenuItem::Separator;
        let mut rows = vec![
            Self::row("Open Main Window".into(), Some(Choice::Main)),
            Separator,
        ];
        if !self.menu.sessions.is_empty() {
            rows.push(Self::row("Sessions".into(), None));
            rows.extend(
                self.menu
                    .sessions
                    .iter()
                    .map(|(name, action)| Self::row(name.clone(), Some(action.clone()))),
            );
            rows.push(Separator);
        }
        if !self.menu.forwards.is_empty() {
            rows.push(Self::row("Port Forwarding".into(), None));
            rows.extend(
                self.menu
                    .forwards
                    .iter()
                    .map(|(name, action)| Self::row(name.clone(), action.clone())),
            );
            rows.push(Separator);
        }
        rows.push(Self::row("Quit".into(), Some(Choice::Quit)));
        rows
    }
}

pub(super) struct StatusItem {
    changes: watch::Sender<Menu>,
    online: Arc<AtomicU8>,
}
impl StatusItem {
    pub(super) fn new(
        runtime: &tokio::runtime::Handle,
        menu: Menu,
        publish: impl Fn(Choice) + Send + 'static,
    ) -> Self {
        let (changes, mut updates) = watch::channel(menu.clone());
        // A watcher may appear later. The service sets this false immediately if
        // registration finds no host, then restores it when the desktop reappears.
        let online = Arc::new(AtomicU8::new(0));
        let state = online.clone();
        runtime.spawn(async move {
            let service = Service {
                menu,
                events: Box::new(publish),
                online: state.clone(),
            };
            // With no watcher ksni reports offline and monitors the bus for one.
            // Do not hide the window simply because DBus registration succeeded.
            let handle = match service.assume_sni_available(true).spawn().await {
                Ok(handle) => handle,
                Err(_) => return,
            };
            let _ = state.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire);
            while updates.changed().await.is_ok() {
                let menu = updates.borrow_and_update().clone();
                if handle.update(move |s| s.menu = menu).await.is_none() {
                    break;
                }
            }
            state.store(2, Ordering::Release);
            handle.shutdown().await;
        });
        Self { changes, online }
    }
    pub(super) fn online(&self) -> bool {
        self.online.load(Ordering::Acquire) == 1
    }
    pub(super) fn update(&self, menu: Menu) {
        self.changes.send_if_modified(|current| {
            if *current == menu {
                false
            } else {
                *current = menu;
                true
            }
        });
    }
}
