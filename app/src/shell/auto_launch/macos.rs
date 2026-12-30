//! SMAppService for the app itself (macOS 13+), never a helper or launch agent.
use objc2::{
    class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject},
};
use objc2_foundation::{NSError, NSString};

#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

fn service() -> Result<Option<Retained<AnyObject>>, String> {
    let Some(class) = AnyClass::get(c"SMAppService") else {
        return Ok(None);
    };
    // SAFETY: NSBundle's mainBundle is process-global. An unbundled executable
    // has no matching CFBundleIdentifier and cannot be a login item.
    let bundle: Retained<AnyObject> = unsafe { msg_send![class!(NSBundle), mainBundle] };
    let id: Option<Retained<NSString>> = unsafe { msg_send![&bundle, bundleIdentifier] };
    if !id.is_some_and(|id| id.to_string() == "com.netcatty.app") {
        return Ok(None);
    }
    // SAFETY: class lookup above gates the 13.0 API. This property is read-only.
    let service: Option<Retained<AnyObject>> = unsafe { msg_send![class, mainAppService] };
    service
        .map(Some)
        .ok_or_else(|| "SMAppService.mainAppService unavailable".to_owned())
}

pub(super) fn read() -> Result<Option<bool>, String> {
    let Some(service) = service()? else {
        return Ok(None);
    };
    // SAFETY: SMAppServiceStatus is an NSInteger in SMAppService.h.
    super::login_status(unsafe { msg_send![&service, status] }).map(Some)
}

pub(super) fn write(enabled: bool) -> Result<(), String> {
    let service = service()?.ok_or_else(|| super::UNSUPPORTED.to_owned())?;
    // SAFETY: objc2 supplies NSError** and verifies BOOL success for both methods.
    let result: Result<(), Retained<NSError>> = unsafe {
        if enabled {
            msg_send![&service, registerAndReturnError: _]
        } else {
            msg_send![&service, unregisterAndReturnError: _]
        }
    };
    result.map_err(|error| error.localizedDescription().to_string())
}

/// Only valid during AppKit's didFinishLaunching callback. Ordinary Dock launches
/// also deliver 'oapp' but lack the login-item marker.
pub(super) fn opened_at_login() -> bool {
    // SAFETY: queried synchronously on the main thread. Apple Event codes and
    // keywords are four-byte OSType values, per AppleEvents.h and AERegistry.h.
    unsafe {
        let manager: Retained<AnyObject> =
            msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
        let event: Option<Retained<AnyObject>> = msg_send![&manager, currentAppleEvent];
        let Some(event) = event else { return false };
        let id: u32 = msg_send![&event, eventID];
        let marker: Option<Retained<AnyObject>> =
            msg_send![&event, paramDescriptorForKeyword: u32::from_be_bytes(*b"prdt")];
        let value = marker.map(|m| msg_send![&m, enumCodeValue]);
        super::login_event(id, value)
    }
}
