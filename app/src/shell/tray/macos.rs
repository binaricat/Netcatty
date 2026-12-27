use super::placement;
use gpui_kit::{Bounds, point, px, size};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
use objc2_app_kit::{NSImage, NSStatusBar, NSStatusBarButton, NSStatusItem};
use objc2_foundation::{MainThreadMarker, NSData, NSObject, NSRect, NSSize, ns_string};

type Sender = async_channel::Sender<super::TrayEvent>;

define_class!(
    // NSObject imposes no additional subclassing requirements. The target
    // and status item both live on AppKit's main thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Sender]
    struct NetcattyStatusTarget;

    impl NetcattyStatusTarget {
        #[unsafe(method(toggleNetcattyTray:))]
        fn toggle(&self, button: &NSStatusBarButton) {
            let Some(window) = button.window() else { return };
            let Some(screen) = window.screen() else { return };
            let frame = screen.frame();
            let top = frame.origin.y + frame.size.height;
            let display = screen.deviceDescription().objectForKey(ns_string!("NSScreenNumber"))
                .and_then(|number| number.downcast::<objc2_foundation::NSNumber>().ok())
                .map(|number| gpui_kit::DisplayId::new(number.unsignedIntValue() as u64));
            let top_down = |r: NSRect| Bounds::new(
                point(px((r.origin.x - frame.origin.x) as f32), px((top - r.origin.y - r.size.height) as f32)),
                size(px(r.size.width as f32), px(r.size.height as f32))
            );
            let anchor = window.convertRectToScreen(button.convertRect_toView(button.bounds(), None));
            let bounds = placement::place(top_down(anchor), top_down(screen.visibleFrame()));
            let _ = self.ivars().try_send(super::TrayEvent::Panel(super::Location { bounds, display }));
        }
    }
);

pub(super) struct StatusItem {
    item: Retained<NSStatusItem>,
    _target: Retained<NetcattyStatusTarget>,
}

impl StatusItem {
    pub(super) fn new(events: Sender) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let data = NSData::with_bytes(include_bytes!(
            "../../../assets/tray/tray-iconTemplate@2x.png"
        ));
        let image = NSImage::initWithData(NSImage::alloc(), &data)?;
        image.setSize(NSSize::new(16., 16.));
        image.setTemplate(true);
        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(-1.);
        let Some(button) = item.button(mtm) else {
            bar.removeStatusItem(&item);
            return None;
        };
        let target = NetcattyStatusTarget::alloc(mtm).set_ivars(events);
        // NSObject's init takes no parameters and returns the initialized object.
        let target: Retained<NetcattyStatusTarget> = unsafe { msg_send![super(target), init] };
        button.setImage(Some(&image));
        button.setToolTip(Some(ns_string!("Netcatty")));
        // AppKit holds an unretained action target; this struct owns it until
        // the status item is removed in Drop.
        unsafe {
            button.setTarget(Some(&target));
            button.setAction(Some(sel!(toggleNetcattyTray:)));
        }
        Some(Self {
            item,
            _target: target,
        })
    }
}

impl Drop for StatusItem {
    fn drop(&mut self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}

pub(crate) fn native_window(w: &gpui_kit::Window) -> Option<Retained<objc2_app_kit::NSWindow>> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = HasWindowHandle::window_handle(w).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // The handle borrows GPUI's NSView on its main thread. Its window is retained
    // before that borrow ends.
    let view: &objc2_app_kit::NSView = unsafe { handle.ns_view.cast().as_ref() };
    view.window()
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = async_channel::Sender<()>]
    struct ExitTarget;
    impl ExitTarget {
        #[unsafe(method(netcattyDidExitFullscreen:))]
        fn did_exit(&self, _: &objc2_foundation::NSNotification) {
            let _ = self.ivars().try_send(());
        }
    }
);

pub(super) struct ExitObserver {
    target: Retained<ExitTarget>,
    pub receive: async_channel::Receiver<()>,
}

impl ExitObserver {
    pub(super) fn new(window: &objc2_app_kit::NSWindow) -> Self {
        let (send, receive) = async_channel::bounded(1);
        let target = ExitTarget::alloc(window.mtm()).set_ivars(send);
        let target: Retained<ExitTarget> = unsafe { msg_send![super(target), init] };
        // The selector has the notification center's one-argument signature.
        // The registration is scoped to this main window and removed in Drop.
        unsafe {
            objc2_foundation::NSNotificationCenter::defaultCenter()
                .addObserver_selector_name_object(
                    &target,
                    sel!(netcattyDidExitFullscreen:),
                    Some(objc2_app_kit::NSWindowDidExitFullScreenNotification),
                    Some(window),
                );
        }
        Self { target, receive }
    }
}
impl Drop for ExitObserver {
    fn drop(&mut self) {
        unsafe {
            objc2_foundation::NSNotificationCenter::defaultCenter().removeObserver(&self.target)
        };
    }
}
