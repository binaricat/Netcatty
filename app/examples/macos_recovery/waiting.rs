use std::io::{self, IsTerminal, Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;

const EN: &str = "Netcatty is still starting. Please wait. If a system authorization prompt appears, review it before continuing.";
const ZH: &str =
    "Netcatty 仍在启动，请耐心等待。如有系统授权提示，请先核对提示内容，再决定是否继续。";

// Dropping the sender closes the panel's stdin. The monitor never waits on UI or logging.
pub(super) fn notify() -> mpsc::Sender<()> {
    let (done, receiver) = mpsc::channel();
    let _ = std::thread::Builder::new().spawn(move || {
        let _ = writeln!(
            io::stderr(),
            "{EN}\n{ZH}\nCtrl-C stops only the terminal helper. Ctrl-C 仅停止终端助手。"
        );
        if io::stderr().is_terminal() {
            return;
        }
        #[cfg(not(test))]
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        #[cfg(test)]
        let Some(exe) = std::env::var_os("NETCATTY_TEST_PANEL") else {
            return;
        };
        if let Ok(mut panel) = Command::new(exe)
            .arg("--waiting-panel")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            #[cfg(test)]
            let _ = writeln!(io::stderr(), "panel spawned {}", panel.id());
            let _ = receiver.recv();
            drop(panel.stdin.take());
            let _ = panel.wait();
        }
    });
    done
}

pub(super) fn panel() -> io::Result<()> {
    use objc2::{MainThreadMarker, class, msg_send, rc::Retained};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSScreen, NSView,
        NSWindow, NSWindowStyleMask,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
    std::thread::Builder::new().spawn(|| {
        let _ = io::stdin().read(&mut [0]);
        std::process::exit(0);
    })?;
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    if app.activationPolicy() != NSApplicationActivationPolicy::Accessory
        && !app.setActivationPolicy(NSApplicationActivationPolicy::Accessory)
    {
        return Err(io::Error::other("Cannot present accessory panel"));
    }
    let Some(screen) = NSScreen::mainScreen(mtm) else {
        return Err(io::Error::other("No display"));
    };
    let frame = screen.visibleFrame();
    let rect = NSRect::new(
        NSPoint::new(
            frame.origin.x + frame.size.width - 446.,
            frame.origin.y + 16.,
        ),
        NSSize::new(430., 130.),
    );
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::NonactivatingPanel;
    // SAFETY: AppKit main thread; NSPanel and NSTextField inherit NSWindow and NSView.
    unsafe {
        let alloc: objc2::rc::Allocated<NSWindow> = msg_send![class!(NSPanel), alloc];
        let panel: Retained<NSWindow> = msg_send![alloc, initWithContentRect: rect, styleMask: style, backing: NSBackingStoreType::Buffered, defer: false];
        panel.setReleasedWhenClosed(false);
        panel.setHidesOnDeactivate(false);
        panel.setLevel(0);
        panel.setTitle(&NSString::from_str("Netcatty"));
        let label: Retained<NSView> = msg_send![class!(NSTextField), wrappingLabelWithString: &*NSString::from_str(&format!("{EN}\n\n{ZH}"))];
        label.setFrame(NSRect::new(NSPoint::new(16., 8.), NSSize::new(398., 110.)));
        panel.contentView().unwrap().addSubview(&label);
        panel.orderFrontRegardless();
        app.run();
    }
    Ok(())
}
