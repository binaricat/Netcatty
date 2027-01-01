//! AppKit may already have an application, Window or other host menu. Keep
//! those instances and remove only our item by identity, never by title.
use super::{ApplicationMenu, HostCommandContribution, dispatch, starts_group};
use gpui_kit::{App, Task};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSImage, NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSData, NSObject, NSSize, NSString, ns_string};

type Sender = async_channel::Sender<(usize, bool)>;

define_class!(
    // AppKit only delivers menu actions on the main thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Sender]
    struct NetcattyPluginMenuTarget;
    impl NetcattyPluginMenuTarget {
        #[unsafe(method(invokeNetcattyPlugin:))]
        fn invoke(&self, item: &NSMenuItem) {
            let alternate = NSEvent::modifierFlags_class().contains(NSEventModifierFlags::Option);
            let _ = self.ivars().try_send((item.tag() as usize, alternate));
        }
    }
);

pub(super) struct Installed {
    main: Retained<NSMenu>,
    item: Retained<NSMenuItem>,
    _target: Retained<NetcattyPluginMenuTarget>,
    _listener: Task<()>,
}

impl Drop for Installed {
    fn drop(&mut self) {
        if self.main.indexOfItem(&self.item) >= 0 {
            self.main.removeItem(&self.item);
        }
    }
}

fn main_menu(app: &NSApplication, mtm: MainThreadMarker, cx: &App) -> Retained<NSMenu> {
    let main = app.mainMenu().unwrap_or_else(|| NSMenu::new(mtm));
    let submenu = if main.numberOfItems() == 0 {
        // The first item always becomes the application menu on macOS.
        let root = NSMenuItem::new(mtm);
        let submenu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Netcatty"));
        root.setSubmenu(Some(&submenu));
        main.addItem(&root);
        Some(submenu)
    } else {
        // AppKit can supply the application item with an empty submenu at launch.
        main.itemAtIndex(0).and_then(|root| root.submenu())
    };
    if let Some(submenu) = submenu.filter(|menu| menu.numberOfItems() == 0) {
        let messages = netcatty_ui::i18n::Messages::current(cx);
        // Both selectors are NSApplication actions handled via the responder chain.
        unsafe {
            submenu.addItemWithTitle_action_keyEquivalent(
                &NSString::from_str(&format!(
                    "{} Netcatty",
                    messages.text("toolbar.layout.hide")
                )),
                Some(sel!(hide:)),
                ns_string!("h"),
            );
            submenu.addItemWithTitle_action_keyEquivalent(
                &NSString::from_str(messages.text("tray.quit")),
                Some(sel!(terminate:)),
                ns_string!("q"),
            );
        }
    }
    if app.mainMenu().is_none() {
        app.setMainMenu(Some(&main));
    }
    main
}

pub(super) fn ensure_default_menu(cx: &App) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let _ = main_menu(&app, mtm, cx);
}

fn icon(row: &HostCommandContribution, dark: bool, cx: &App) -> Option<Retained<NSImage>> {
    let data = if let Some(png) = row.icon_png(dark) {
        NSData::with_bytes(png)
    } else if !row.icon.is_empty() {
        let name = crate::chrome::plugins::resolve_plugin_contribution_icon(Some(&row.icon));
        let svg = cx.asset_source().load(name.path().as_ref()).ok()??;
        NSData::with_bytes(&svg)
    } else {
        return None;
    };
    let image = NSImage::initWithData(NSImage::alloc(), &data)?;
    image.setSize(NSSize::new(16., 16.));
    image.setTemplate(row.icon_png(dark).is_none());
    Some(image)
}

impl Installed {
    pub(super) fn new(cx: &mut App) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let menu = cx.global::<ApplicationMenu>();
        let app = NSApplication::sharedApplication(mtm);
        let main = main_menu(&app, mtm, cx);
        let (send, recv) = async_channel::bounded(32);
        let allocated = NetcattyPluginMenuTarget::alloc(mtm).set_ivars(send);
        // NSObject's init takes no arguments.
        let target: Retained<NetcattyPluginMenuTarget> =
            unsafe { msg_send![super(allocated), init] };
        let title = NSString::from_str(&menu.title);
        let submenu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &title);
        submenu.setAutoenablesItems(false);
        for (i, row) in menu.rows.iter().enumerate() {
            if starts_group(&menu.rows, i) {
                submenu.addItem(&NSMenuItem::separatorItem(mtm));
            }
            let item = NSMenuItem::new(mtm);
            // The shell already owns shortcuts. Registering them a second time
            // as native equivalents would bypass its typing and terminal guards.
            let label = if row.shortcut.is_empty() {
                row.title.clone()
            } else {
                format!("{}\t{}", row.title, row.shortcut)
            };
            item.setTitle(&NSString::from_str(&label));
            item.setTag(i as isize);
            item.setEnabled(row.enabled);
            item.setState(if row.checked == Some(true) { 1 } else { 0 });
            if let Some(image) = icon(row, menu.dark, cx) {
                item.setImage(Some(&image));
            }
            // AppKit holds an unretained target. Installed owns it until
            // drop removes the matching submenu.
            unsafe {
                item.setTarget(Some(&target));
                item.setAction(Some(sel!(invokeNetcattyPlugin:)));
            }
            submenu.addItem(&item);
        }
        let item = NSMenuItem::new(mtm);
        item.setTitle(&title);
        item.setSubmenu(Some(&submenu));
        let index = app
            .windowsMenu()
            .map(|window| main.indexOfItemWithSubmenu(Some(&window)))
            .filter(|index| *index > 0)
            .unwrap_or_else(|| main.numberOfItems());
        main.insertItem_atIndex(&item, index);
        let owner = menu.owner;
        let listener = cx.spawn(async move |cx| {
            while let Ok((index, alternate)) = recv.recv().await {
                if owner
                    .update(cx, |_, window, cx| {
                        if let Some(row) = cx.global::<ApplicationMenu>().rows.get(index).cloned() {
                            dispatch(row, alternate, window, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Some(Self {
            main,
            item,
            _target: target,
            _listener: listener,
        })
    }
}
