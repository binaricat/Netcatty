//! System biometric authentication bridge (macOS Touch ID / Windows Hello status & unlock).
//!
//! 1:1 port of official `electron/bridges/appLockSystemAuthBridge.cjs`.

use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemAuthPlatform {
    #[cfg(any(test, target_os = "macos"))]
    Darwin,
    #[cfg(any(test, target_os = "windows"))]
    Win32,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemAuthStatus {
    pub supported: bool,
    pub available: bool,
    pub platform: SystemAuthPlatform,
    pub label: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemAuthError {
    #[cfg(any(test, target_os = "macos", target_os = "windows"))]
    Cancelled,
    Unavailable,
    Unsupported,
    Failed,
    Disabled,
    NotLocked,
    Locked,
    Incorrect,
}

impl SystemAuthError {
    pub fn as_str(self) -> &'static str {
        match self {
            #[cfg(any(test, target_os = "macos", target_os = "windows"))]
            Self::Cancelled => "cancelled",
            Self::Unavailable => "unavailable",
            Self::Unsupported => "unsupported",
            Self::Failed => "failed",
            Self::Disabled => "disabled",
            Self::NotLocked => "not-locked",
            Self::Locked => "locked",
            Self::Incorrect => "incorrect",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemAuthUnlockResult {
    pub ok: bool,
    pub error: Option<SystemAuthError>,
}

impl SystemAuthUnlockResult {
    pub fn ok() -> Self {
        Self {
            ok: true,
            error: None,
        }
    }

    pub fn err(error: SystemAuthError) -> Self {
        Self {
            ok: false,
            error: Some(error),
        }
    }
}

/// Official `unsupportedStatus()` (`appLockSystemAuthBridge.cjs:19-27`).
pub fn unsupported_status() -> SystemAuthStatus {
    SystemAuthStatus {
        supported: false,
        available: false,
        platform: SystemAuthPlatform::Unsupported,
        label: None,
        reason: None,
    }
}

/// Official `normalizeSystemAuthStatus(input, platform)` (`appLockSystemAuthBridge.cjs:29-40`).
#[cfg(any(test, target_os = "macos", target_os = "windows"))]
pub fn normalize_system_auth_status(
    supported: bool,
    available: bool,
    reason: Option<&str>,
    platform: SystemAuthPlatform,
) -> SystemAuthStatus {
    if platform == SystemAuthPlatform::Unsupported {
        return unsupported_status();
    }
    let label = match platform {
        #[cfg(any(test, target_os = "macos"))]
        SystemAuthPlatform::Darwin => Some("Touch ID".to_owned()),
        #[cfg(any(test, target_os = "windows"))]
        SystemAuthPlatform::Win32 => Some("Windows Hello".to_owned()),
        SystemAuthPlatform::Unsupported => None,
    };
    SystemAuthStatus {
        supported,
        available,
        platform,
        label,
        reason: reason.filter(|s| !s.is_empty()).map(str::to_owned),
    }
}

#[cfg(any(test, target_os = "windows"))]
/// Official `normalizeSystemAuthUnlockResult(input)` (`appLockSystemAuthBridge.cjs:42-54`).
pub fn normalize_system_auth_unlock_result(
    ok: bool,
    raw_error: Option<&str>,
) -> SystemAuthUnlockResult {
    if ok {
        return SystemAuthUnlockResult::ok();
    }
    let error = match raw_error {
        Some("Canceled" | "cancelled" | "RetriesExhausted") => SystemAuthError::Cancelled,
        Some(
            "DeviceNotPresent"
            | "NotConfiguredForUser"
            | "DisabledByPolicy"
            | "DeviceBusy"
            | "unavailable",
        ) => SystemAuthError::Unavailable,
        Some("unsupported") => SystemAuthError::Unsupported,
        Some("failed") => SystemAuthError::Failed,
        _ => SystemAuthError::Failed,
    };
    SystemAuthUnlockResult::err(error)
}

/// Abstract system auth backend for native Touch ID / Windows Hello and deterministic tests.
pub trait SystemAuthProvider: Send + Sync {
    fn get_status(&self) -> SystemAuthStatus;
    fn request_unlock(&self, localized_reason: &str) -> SystemAuthUnlockResult;
}

/// Unsupported fallback provider (Linux / non-biometric hosts).
pub struct UnsupportedSystemAuthProvider;

impl SystemAuthProvider for UnsupportedSystemAuthProvider {
    fn get_status(&self) -> SystemAuthStatus {
        unsupported_status()
    }

    fn request_unlock(&self, _localized_reason: &str) -> SystemAuthUnlockResult {
        SystemAuthUnlockResult::err(SystemAuthError::Unsupported)
    }
}

/// Native macOS Touch ID provider using `LocalAuthentication.framework` (`LAContext`).
///
/// Mirrors `electron/bridges/appLockSystemAuthBridge.cjs:115-140`:
/// - `canEvaluatePolicy:LAPolicyDeviceOwnerAuthenticationWithBiometrics` (`1`)
/// - `evaluatePolicy:1 localizedReason:"Unlock Netcatty" reply:`
/// - Any rejected prompt maps to `{ ok: false, error: "cancelled" }` regardless of locale.
#[cfg(target_os = "macos")]
pub struct MacTouchIdProvider;

#[cfg(target_os = "macos")]
mod macos_la {
    use super::*;
    use block2::RcBlock;
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2_foundation::NSString;
    use std::ptr::null_mut;
    use std::sync::mpsc;
    use std::time::Duration;

    #[link(name = "LocalAuthentication", kind = "framework")]
    unsafe extern "C" {}

    // LAPolicyDeviceOwnerAuthenticationWithBiometrics = 1
    const LA_POLICY_BIOMETRICS: isize = 1;

    pub(super) fn can_prompt_touch_id() -> bool {
        let Some(cls) = AnyClass::get(c"LAContext") else {
            return false;
        };
        unsafe {
            let ctx: *mut AnyObject = msg_send![cls, new];
            if ctx.is_null() {
                return false;
            }
            let mut err: *mut AnyObject = null_mut();
            let can: Bool = msg_send![ctx, canEvaluatePolicy: LA_POLICY_BIOMETRICS, error: &mut err];
            let _: () = msg_send![ctx, release];
            can.as_bool()
        }
    }

    pub(super) fn prompt_touch_id(reason: &str) -> SystemAuthUnlockResult {
        let Some(cls) = AnyClass::get(c"LAContext") else {
            return SystemAuthUnlockResult::err(SystemAuthError::Unavailable);
        };
        unsafe {
            let ctx: *mut AnyObject = msg_send![cls, new];
            if ctx.is_null() {
                return SystemAuthUnlockResult::err(SystemAuthError::Unavailable);
            }
            let mut err: *mut AnyObject = null_mut();
            let can: Bool = msg_send![ctx, canEvaluatePolicy: LA_POLICY_BIOMETRICS, error: &mut err];
            if !can.as_bool() {
                let _: () = msg_send![ctx, release];
                return SystemAuthUnlockResult::err(SystemAuthError::Unavailable);
            }
            let (tx, rx) = mpsc::channel::<bool>();
            let block = RcBlock::new(move |success: Bool, _error: *mut AnyObject| {
                let _ = tx.send(success.as_bool());
            });
            let ns_reason = NSString::from_str(if reason.is_empty() {
                "Unlock Netcatty"
            } else {
                reason
            });
            let _: () = msg_send![
                ctx,
                evaluatePolicy: LA_POLICY_BIOMETRICS,
                localizedReason: &*ns_reason,
                reply: &*block
            ];
            let outcome = rx.recv_timeout(Duration::from_secs(120));
            let _: () = msg_send![ctx, release];
            match outcome {
                Ok(true) => SystemAuthUnlockResult::ok(),
                // Match official `appLockSystemAuthBridge.cjs:133-139`: localized rejection maps to cancelled.
                Ok(false) | Err(_) => SystemAuthUnlockResult::err(SystemAuthError::Cancelled),
            }
        }
    }
}

#[cfg(target_os = "macos")]
impl SystemAuthProvider for MacTouchIdProvider {
    fn get_status(&self) -> SystemAuthStatus {
        let available = macos_la::can_prompt_touch_id();
        normalize_system_auth_status(
            true,
            available,
            if available { None } else { Some("unavailable") },
            SystemAuthPlatform::Darwin,
        )
    }

    fn request_unlock(&self, localized_reason: &str) -> SystemAuthUnlockResult {
        macos_la::prompt_touch_id(localized_reason)
    }
}

/// Native Windows Hello provider using the Windows Runtime consent verifier.
#[cfg(target_os = "windows")]
pub struct WindowsHelloProvider;

#[cfg(target_os = "windows")]
mod windows_hello {
    use super::*;
    use windows::Security::Credentials::UI::{
        UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability,
    };
    use windows::Win32::Foundation::{HWND, LPARAM, RPC_E_CHANGED_MODE};
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::System::WinRT::{
        IUserConsentVerifierInterop, RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindowThreadProcessId, IsWindowVisible,
    };
    use windows::core::{BOOL, HSTRING, Result, factory};

    struct Apartment(bool);

    impl Apartment {
        fn initialize() -> Result<Self> {
            // A successful call (including S_FALSE) must be balanced on this thread.
            match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
                Ok(()) => Ok(Self(true)),
                Err(error) if error.code() == RPC_E_CHANGED_MODE => Ok(Self(false)),
                Err(error) => Err(error),
            }
        }
    }

    impl Drop for Apartment {
        fn drop(&mut self) {
            if self.0 {
                unsafe { RoUninitialize() };
            }
        }
    }

    pub(super) fn availability_status(
        availability: Result<UserConsentVerifierAvailability>,
    ) -> SystemAuthStatus {
        let reason = match availability {
            Ok(UserConsentVerifierAvailability::Available) => None,
            Ok(UserConsentVerifierAvailability::DeviceNotPresent) => Some("DeviceNotPresent"),
            Ok(UserConsentVerifierAvailability::NotConfiguredForUser) => {
                Some("NotConfiguredForUser")
            }
            Ok(UserConsentVerifierAvailability::DisabledByPolicy) => Some("DisabledByPolicy"),
            Ok(UserConsentVerifierAvailability::DeviceBusy) => Some("DeviceBusy"),
            Ok(_) => Some("Unknown"),
            Err(_) => Some("failed"),
        };
        normalize_system_auth_status(true, reason.is_none(), reason, SystemAuthPlatform::Win32)
    }

    pub(super) fn get_status() -> SystemAuthStatus {
        availability_status((|| {
            let _apartment = Apartment::initialize()?;
            UserConsentVerifier::CheckAvailabilityAsync()?.join()
        })())
    }

    pub(super) fn verification_result(
        result: Result<UserConsentVerificationResult>,
    ) -> SystemAuthUnlockResult {
        let raw_error = match result {
            Ok(UserConsentVerificationResult::Verified) => return SystemAuthUnlockResult::ok(),
            Ok(UserConsentVerificationResult::Canceled) => "Canceled",
            Ok(UserConsentVerificationResult::RetriesExhausted) => "RetriesExhausted",
            Ok(UserConsentVerificationResult::DeviceNotPresent) => "DeviceNotPresent",
            Ok(UserConsentVerificationResult::NotConfiguredForUser) => "NotConfiguredForUser",
            Ok(UserConsentVerificationResult::DisabledByPolicy) => "DisabledByPolicy",
            Ok(UserConsentVerificationResult::DeviceBusy) => "DeviceBusy",
            Ok(_) | Err(_) => "failed",
        };
        normalize_system_auth_unlock_result(false, Some(raw_error))
    }

    fn is_current_process_window(hwnd: HWND) -> bool {
        let mut process_id = 0;
        !hwnd.is_invalid()
            && unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process_id)) } != 0
            && process_id == unsafe { GetCurrentProcessId() }
    }

    fn netcatty_window() -> Option<HWND> {
        let foreground = unsafe { GetForegroundWindow() };
        if is_current_process_window(foreground) {
            return Some(foreground);
        }

        unsafe extern "system" fn find_visible_window(hwnd: HWND, param: LPARAM) -> BOOL {
            if is_current_process_window(hwnd) && unsafe { IsWindowVisible(hwnd) }.as_bool() {
                // EnumWindows invokes this callback synchronously with our result slot.
                unsafe { *(param.0 as *mut Option<HWND>) = Some(hwnd) };
                return BOOL(0);
            }
            BOOL(1)
        }

        let mut window: Option<HWND> = None;
        // Stopping enumeration after finding a window also returns an error.
        let _ = unsafe {
            EnumWindows(
                Some(find_visible_window),
                LPARAM(&mut window as *mut Option<HWND> as isize),
            )
        };
        window
    }

    pub(super) fn request_unlock(reason: &str) -> SystemAuthUnlockResult {
        verification_result((|| {
            let _apartment = Apartment::initialize()?;
            let message = HSTRING::from(if reason.is_empty() {
                "Unlock Netcatty"
            } else {
                reason
            });
            // A delayed background unlock may run while another app is in the foreground.
            let hwnd = netcatty_window();
            let operation = if let Some(hwnd) = hwnd {
                factory::<UserConsentVerifier, IUserConsentVerifierInterop>().and_then(|interop| {
                    // Only a window owned by this process may parent the prompt.
                    unsafe { interop.RequestVerificationForWindowAsync(hwnd, &message) }
                })
            } else {
                UserConsentVerifier::RequestVerificationAsync(&message)
            };
            let result = operation.and_then(|operation| operation.join());
            if hwnd.is_some() {
                // Older Windows versions may lack interop; also handle async interop errors.
                result.or_else(|_| UserConsentVerifier::RequestVerificationAsync(&message)?.join())
            } else {
                result
            }
        })())
    }
}

#[cfg(target_os = "windows")]
impl SystemAuthProvider for WindowsHelloProvider {
    fn get_status(&self) -> SystemAuthStatus {
        // Status is also queried from the UI thread: wait on a worker with its own apartment.
        std::thread::spawn(windows_hello::get_status)
            .join()
            .unwrap_or_else(|_| {
                normalize_system_auth_status(true, false, Some("failed"), SystemAuthPlatform::Win32)
            })
    }

    fn request_unlock(&self, localized_reason: &str) -> SystemAuthUnlockResult {
        windows_hello::request_unlock(localized_reason)
    }
}

pub fn default_system_auth_provider() -> Arc<dyn SystemAuthProvider> {
    #[cfg(target_os = "macos")]
    {
        Arc::new(MacTouchIdProvider)
    }
    #[cfg(target_os = "windows")]
    {
        Arc::new(WindowsHelloProvider)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Arc::new(UnsupportedSystemAuthProvider)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_auth_status_and_error_normalization_match_official_tests() {
        let unsupported = unsupported_status();
        assert!(!unsupported.supported);
        assert!(!unsupported.available);
        assert_eq!(unsupported.platform, SystemAuthPlatform::Unsupported);
        assert_eq!(unsupported.label, None);
        assert_eq!(unsupported.reason, None);

        let mac_ok = normalize_system_auth_status(true, true, None, SystemAuthPlatform::Darwin);
        assert_eq!(mac_ok.label.as_deref(), Some("Touch ID"));
        assert!(mac_ok.supported && mac_ok.available);
        assert_eq!(mac_ok.reason, None);

        let mac_unavail = normalize_system_auth_status(
            true,
            false,
            Some("unavailable"),
            SystemAuthPlatform::Darwin,
        );
        assert_eq!(mac_unavail.label.as_deref(), Some("Touch ID"));
        assert!(!mac_unavail.available);
        assert_eq!(mac_unavail.reason.as_deref(), Some("unavailable"));

        let win = normalize_system_auth_status(true, true, Some(""), SystemAuthPlatform::Win32);
        assert_eq!(win.label.as_deref(), Some("Windows Hello"));
        assert_eq!(win.reason, None);

        assert_eq!(
            normalize_system_auth_unlock_result(true, None),
            SystemAuthUnlockResult::ok()
        );
        for raw in ["Canceled", "cancelled", "RetriesExhausted"] {
            assert_eq!(
                normalize_system_auth_unlock_result(false, Some(raw)),
                SystemAuthUnlockResult::err(SystemAuthError::Cancelled)
            );
        }
        for raw in [
            "DeviceNotPresent",
            "NotConfiguredForUser",
            "DisabledByPolicy",
            "DeviceBusy",
            "unavailable",
        ] {
            assert_eq!(
                normalize_system_auth_unlock_result(false, Some(raw)),
                SystemAuthUnlockResult::err(SystemAuthError::Unavailable)
            );
        }
        assert_eq!(
            normalize_system_auth_unlock_result(false, Some("unsupported")),
            SystemAuthUnlockResult::err(SystemAuthError::Unsupported)
        );
        assert_eq!(
            normalize_system_auth_unlock_result(false, Some("unknown-native-code")),
            SystemAuthUnlockResult::err(SystemAuthError::Failed)
        );
    }

    #[test]
    fn windows_hello_status_retains_platform_label_and_unavailability_reason() {
        let available = normalize_system_auth_status(true, true, None, SystemAuthPlatform::Win32);
        assert!(available.supported && available.available);
        assert_eq!(available.platform, SystemAuthPlatform::Win32);
        assert_eq!(available.label.as_deref(), Some("Windows Hello"));
        assert_eq!(available.reason, None);

        for reason in [
            "DeviceNotPresent",
            "NotConfiguredForUser",
            "DisabledByPolicy",
            "DeviceBusy",
            "Unknown",
            "failed",
        ] {
            let status =
                normalize_system_auth_status(true, false, Some(reason), SystemAuthPlatform::Win32);
            assert!(status.supported);
            assert!(!status.available);
            assert_eq!(status.platform, SystemAuthPlatform::Win32);
            assert_eq!(status.label.as_deref(), Some("Windows Hello"));
            assert_eq!(status.reason.as_deref(), Some(reason));
        }
    }

    #[test]
    fn windows_hello_unlock_errors_fail_closed() {
        for raw in [None, Some("Unknown"), Some("failed"), Some("")] {
            assert_eq!(
                normalize_system_auth_unlock_result(false, raw),
                SystemAuthUnlockResult::err(SystemAuthError::Failed),
            );
        }
        assert_eq!(SystemAuthError::Cancelled.as_str(), "cancelled");
        assert_eq!(SystemAuthError::Unavailable.as_str(), "unavailable");
        assert_eq!(SystemAuthError::Failed.as_str(), "failed");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_hello_native_availability_and_results_match_bridge() {
        use windows::Security::Credentials::UI::{
            UserConsentVerificationResult as Verification,
            UserConsentVerifierAvailability as Availability,
        };
        use windows::Win32::Foundation::E_FAIL;
        use windows::core::Error;

        for (native, reason) in [
            (Availability::Available, None),
            (Availability::DeviceNotPresent, Some("DeviceNotPresent")),
            (
                Availability::NotConfiguredForUser,
                Some("NotConfiguredForUser"),
            ),
            (Availability::DisabledByPolicy, Some("DisabledByPolicy")),
            (Availability::DeviceBusy, Some("DeviceBusy")),
            (Availability(-1), Some("Unknown")),
        ] {
            assert_eq!(
                windows_hello::availability_status(Ok(native)),
                normalize_system_auth_status(
                    true,
                    reason.is_none(),
                    reason,
                    SystemAuthPlatform::Win32
                ),
            );
        }
        assert_eq!(
            windows_hello::availability_status(Err(Error::from_hresult(E_FAIL))),
            normalize_system_auth_status(true, false, Some("failed"), SystemAuthPlatform::Win32),
        );

        for (native, error) in [
            (Verification::Verified, None),
            (Verification::Canceled, Some(SystemAuthError::Cancelled)),
            (
                Verification::RetriesExhausted,
                Some(SystemAuthError::Cancelled),
            ),
            (
                Verification::DeviceNotPresent,
                Some(SystemAuthError::Unavailable),
            ),
            (
                Verification::NotConfiguredForUser,
                Some(SystemAuthError::Unavailable),
            ),
            (
                Verification::DisabledByPolicy,
                Some(SystemAuthError::Unavailable),
            ),
            (Verification::DeviceBusy, Some(SystemAuthError::Unavailable)),
            (Verification(-1), Some(SystemAuthError::Failed)),
        ] {
            assert_eq!(
                windows_hello::verification_result(Ok(native)),
                SystemAuthUnlockResult {
                    ok: error.is_none(),
                    error
                },
            );
        }
        assert_eq!(
            windows_hello::verification_result(Err(Error::from_hresult(E_FAIL))),
            SystemAuthUnlockResult::err(SystemAuthError::Failed),
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_touch_id_status_probe_uses_local_authentication_safely() {
        let provider = MacTouchIdProvider;
        let status = provider.get_status();
        assert!(status.supported);
        assert_eq!(status.platform, SystemAuthPlatform::Darwin);
        assert_eq!(status.label.as_deref(), Some("Touch ID"));
        if status.available {
            assert_eq!(status.reason, None);
        } else {
            assert_eq!(status.reason.as_deref(), Some("unavailable"));
        }
    }
}
