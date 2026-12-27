//! System biometric authentication bridge (macOS Touch ID / Windows Hello status & unlock).
//!
//! 1:1 port of official `electron/bridges/appLockSystemAuthBridge.cjs`.

use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemAuthPlatform {
    Darwin,
    Win32,
    Unsupported,
}

impl SystemAuthPlatform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Darwin => "darwin",
            Self::Win32 => "win32",
            Self::Unsupported => "unsupported",
        }
    }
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
        SystemAuthPlatform::Darwin => Some("Touch ID".to_owned()),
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

/// Abstract biometric auth backend for real macOS LocalAuthentication and deterministic tests.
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

pub fn default_system_auth_provider() -> Arc<dyn SystemAuthProvider> {
    #[cfg(target_os = "macos")]
    {
        Arc::new(MacTouchIdProvider)
    }
    #[cfg(not(target_os = "macos"))]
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
