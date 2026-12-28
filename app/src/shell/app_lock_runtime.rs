//! Central App Lock runtime state machine & biometric unlock coordination.
//!
//! 1:1 port of official `electron/bridges/appLockRuntimeBridge.cjs`.

use crate::chrome::overlays::{AppLockReason, normalize_app_lock_timeout_minutes};
use crate::shell::app_lock_system_auth::{
    SystemAuthError, SystemAuthProvider, SystemAuthStatus, SystemAuthUnlockResult,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppLockRuntimeSnapshot {
    pub initialized: bool,
    pub locked: bool,
    pub reason: Option<AppLockReason>,
    pub version: u64,
    pub last_locked_at_ms: Option<u64>,
    pub last_unlocked_at_ms: Option<u64>,
    pub last_activity_at_ms: Option<u64>,
}

/// Result of `validate_set_system_unlock_enabled`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetSystemUnlockAction {
    /// Disable both `systemUnlockEnabled` and `systemUnlockAutoPromptEnabled`.
    Disable,
    /// Already enabled: only update `systemUnlockAutoPromptEnabled` without re-prompting.
    UpdateAutoPromptOnly { auto_prompt_enabled: bool },
    /// Not yet enabled: caller must run live biometric prompt before persisting `enabled = true`.
    RequireLivePrompt { auto_prompt_enabled: bool },
}

/// Central App Lock runtime state machine (`createAppLockRuntimeBridge` parity).
#[derive(Debug, Clone)]
pub struct AppLockRuntime {
    state: AppLockRuntimeSnapshot,
    password_unlock_failure_count: u32,
    password_attempt: Option<(u64, tokio::sync::watch::Receiver<Option<bool>>)>,
    system_unlock_in_flight: Option<u64>,
}

impl Default for AppLockRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLockRuntime {
    pub fn new() -> Self {
        Self {
            state: AppLockRuntimeSnapshot {
                initialized: false,
                locked: false,
                reason: None,
                version: 0,
                last_locked_at_ms: None,
                last_unlocked_at_ms: None,
                last_activity_at_ms: None,
            },
            password_unlock_failure_count: 0,
            password_attempt: None,
            system_unlock_in_flight: None,
        }
    }

    pub fn snapshot(&self) -> AppLockRuntimeSnapshot {
        self.state.clone()
    }

    pub fn version(&self) -> u64 {
        self.state.version
    }

    pub fn is_locked(&self) -> bool {
        self.state.locked
    }

    pub fn initialize(
        &mut self,
        locked: bool,
        reason: Option<AppLockReason>,
        now_ms: u64,
    ) -> AppLockRuntimeSnapshot {
        self.state.initialized = true;
        self.state.locked = locked;
        self.state.reason = if locked {
            Some(reason.unwrap_or(AppLockReason::Startup))
        } else {
            None
        };
        self.state.last_locked_at_ms = locked.then_some(now_ms);
        self.state.last_unlocked_at_ms = None;
        self.state.last_activity_at_ms = Some(now_ms);
        self.state.version = self.state.version.saturating_add(1);
        self.snapshot()
    }

    /// Official `lock(reason = "manual")`: idempotent when already locked with the same reason.
    /// Re-locking with a different reason (e.g. `Idle` -> `Background`) advances `version`.
    pub fn lock(&mut self, reason: AppLockReason, now_ms: u64) -> AppLockRuntimeSnapshot {
        if self.state.initialized && self.state.locked && self.state.reason == Some(reason) {
            return self.snapshot();
        }
        self.state.initialized = true;
        self.state.locked = true;
        self.state.reason = Some(reason);
        self.state.last_locked_at_ms = Some(now_ms);
        self.state.version = self.state.version.saturating_add(1);
        self.snapshot()
    }

    #[cfg(test)]
    /// Official `setLocked(reason)` guard (`appLockRuntimeBridge.cjs:678-692`).
    pub fn set_locked(
        &mut self,
        reason: AppLockReason,
        can_lock: bool,
        timeout_minutes: u32,
        now_ms: u64,
    ) -> bool {
        if !can_lock {
            return false;
        }
        if reason == AppLockReason::Background
            && !should_lock_on_background_hide(can_lock, timeout_minutes)
        {
            return false;
        }
        let prev_version = self.state.version;
        self.lock(reason, now_ms);
        self.state.version != prev_version
    }

    /// Official `unlock()`: idempotent when already unlocked; stamps fresh activity and resets backoff.
    pub fn unlock(&mut self, now_ms: u64) -> AppLockRuntimeSnapshot {
        self.password_unlock_failure_count = 0;
        self.system_unlock_in_flight = None;
        if self.state.initialized && !self.state.locked && self.state.reason.is_none() {
            return self.snapshot();
        }
        self.state.initialized = true;
        self.state.locked = false;
        self.state.reason = None;
        self.state.last_unlocked_at_ms = Some(now_ms);
        self.state.last_activity_at_ms = Some(now_ms);
        self.state.version = self.state.version.saturating_add(1);
        self.snapshot()
    }

    /// Official `recordActivity(timestamp)` (`appLockRuntimeBridge.cjs:176-193`).
    pub fn record_activity(&mut self, now_ms: u64) -> bool {
        if !self.state.initialized || self.state.locked {
            return false;
        }
        if self.state.last_activity_at_ms == Some(now_ms) {
            return false;
        }
        self.state.last_activity_at_ms = Some(now_ms);
        true
    }

    /// Official idle timeout check (`appLockRuntimeBridge.cjs:62-115`).
    pub fn idle_remaining_ms(&self, timeout_minutes: u32, can_lock: bool, now_ms: u64) -> Option<u64> {
        if !self.state.initialized || self.state.locked || !can_lock {
            return None;
        }
        let normalized = normalize_app_lock_timeout_minutes(timeout_minutes);
        if normalized == 0 {
            return None;
        }
        let elapsed = now_ms.saturating_sub(self.state.last_activity_at_ms?);
        Some((u64::from(normalized) * 60_000).saturating_sub(elapsed))
    }

    /// Concurrent renderers await the same expensive verification and backoff.
    pub fn password_attempt(&mut self) -> (
        tokio::sync::watch::Receiver<Option<bool>>,
        Option<tokio::sync::watch::Sender<Option<bool>>>,
    ) {
        let epoch = self.version();
        if let Some((active_epoch, receiver)) = &self.password_attempt {
            if *active_epoch == epoch {
                return (receiver.clone(), None);
            }
        }
        let (sender, receiver) = tokio::sync::watch::channel(None);
        self.password_attempt = Some((epoch, receiver.clone()));
        (receiver, Some(sender))
    }

    pub fn finish_password_attempt(&mut self, epoch: u64) {
        if self.password_attempt.as_ref().is_some_and(|(active, _)| *active == epoch) {
            self.password_attempt = None;
        }
    }

    /// Exponential password unlock failure backoff (`250 * 2^min(n-1, 3)` ms: 250, 500, 1000, 2000).
    pub fn record_password_unlock_failure(&mut self) -> u64 {
        self.password_unlock_failure_count = self.password_unlock_failure_count.saturating_add(1);
        let shift = self.password_unlock_failure_count.saturating_sub(1).min(3);
        250u64 << shift
    }

    #[cfg(test)]
    pub fn reset_password_unlock_failures(&mut self) {
        self.password_unlock_failure_count = 0;
    }

    pub fn is_system_unlock_in_flight(&self) -> bool {
        self.system_unlock_in_flight.is_some()
    }

    /// Capture the lock presentation epoch before starting a biometric prompt (`appLockRuntimeBridge.cjs:773-787`).
    /// Rejects duplicate concurrent prompts via single-in-flight guard.
    pub fn begin_system_unlock_epoch(
        &mut self,
        can_lock: bool,
        system_unlock_enabled: bool,
    ) -> Result<u64, SystemAuthError> {
        if !can_lock {
            return Err(SystemAuthError::Unavailable);
        }
        if !system_unlock_enabled {
            return Err(SystemAuthError::Disabled);
        }
        if !self.state.locked {
            return Err(SystemAuthError::NotLocked);
        }
        if let Some(existing) = self.system_unlock_in_flight {
            return Ok(existing);
        }
        let epoch = self.state.version;
        self.system_unlock_in_flight = Some(epoch);
        Ok(epoch)
    }

    pub fn release_system_unlock_epoch(&mut self, epoch: u64) {
        if self.system_unlock_in_flight == Some(epoch) {
            self.system_unlock_in_flight = None;
        }
    }

    /// Complete a biometric prompt, rejecting stale lock epochs or disabled settings (`appLockRuntimeBridge.cjs:795-829`).
    pub fn complete_system_unlock_epoch(
        &mut self,
        prompt_epoch: u64,
        auth_result: SystemAuthUnlockResult,
        can_lock: bool,
        system_unlock_enabled: bool,
        now_ms: u64,
    ) -> SystemAuthUnlockResult {
        self.release_system_unlock_epoch(prompt_epoch);
        if !auth_result.ok {
            return SystemAuthUnlockResult::err(auth_result.error.unwrap_or(SystemAuthError::Failed));
        }
        if !can_lock || !system_unlock_enabled {
            return SystemAuthUnlockResult::err(SystemAuthError::Disabled);
        }
        if !self.state.locked || self.state.version != prompt_epoch {
            return SystemAuthUnlockResult::err(SystemAuthError::NotLocked);
        }
        self.unlock(now_ms);
        SystemAuthUnlockResult::ok()
    }

    /// Official `setSystemUnlockEnabled` decision logic (`appLockRuntimeBridge.cjs:625-676`).
    pub fn plan_set_system_unlock_enabled(
        &self,
        can_lock: bool,
        currently_enabled: bool,
        desired_enabled: bool,
        desired_auto_prompt: bool,
        current_password_provided: bool,
        current_password_valid: bool,
    ) -> Result<SetSystemUnlockAction, SystemAuthError> {
        if !can_lock {
            return Err(SystemAuthError::Unavailable);
        }
        if !desired_enabled {
            if self.state.locked && !current_password_provided {
                return Err(SystemAuthError::Locked);
            }
            if current_password_provided && !current_password_valid {
                return Err(SystemAuthError::Incorrect);
            }
            return Ok(SetSystemUnlockAction::Disable);
        }
        if currently_enabled {
            return Ok(SetSystemUnlockAction::UpdateAutoPromptOnly {
                auto_prompt_enabled: desired_auto_prompt,
            });
        }
        Ok(SetSystemUnlockAction::RequireLivePrompt {
            auto_prompt_enabled: desired_auto_prompt,
        })
    }

    /// Execute synchronous/blocking enable flow against a `SystemAuthProvider` (`11d1-034`).
    pub fn confirm_enable_system_unlock(
        provider: &dyn SystemAuthProvider,
    ) -> Result<SystemAuthStatus, SystemAuthError> {
        let status = provider.get_status();
        if !status.supported {
            return Err(SystemAuthError::Unsupported);
        }
        if !status.available {
            return Err(SystemAuthError::Unavailable);
        }
        let result = provider.request_unlock("Unlock Netcatty");
        if result.ok {
            Ok(status)
        } else {
            Err(result.error.unwrap_or(SystemAuthError::Failed))
        }
    }
}

#[cfg(test)]
/// Official `shouldLockOnBackgroundHide` (`appLockSettingsStore.cjs:140-143`).
pub fn should_lock_on_background_hide(can_lock: bool, timeout_minutes: u32) -> bool {
    can_lock && normalize_app_lock_timeout_minutes(timeout_minutes) > 0
}

pub fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::app_lock_system_auth::{
        SystemAuthPlatform, normalize_system_auth_status,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn concurrent_password_submissions_share_work_only_within_a_lock_epoch() {
        let mut runtime = AppLockRuntime::new();
        runtime.initialize(true, Some(AppLockReason::Startup), 1);
        let first_epoch = runtime.version();
        let (first, sender) = runtime.password_attempt();
        let (second, duplicate_sender) = runtime.password_attempt();
        assert!(duplicate_sender.is_none());
        sender.unwrap().send(Some(false)).unwrap();
        assert_eq!(*first.borrow(), Some(false));
        assert_eq!(*second.borrow(), Some(false));

        runtime.unlock(2);
        runtime.lock(AppLockReason::Manual, 3);
        let (fresh, sender) = runtime.password_attempt();
        runtime.finish_password_attempt(first_epoch);
        assert!(sender.is_some());
        assert_eq!(*fresh.borrow(), None);
        assert!(runtime.password_attempt().1.is_none());
        runtime.finish_password_attempt(runtime.version());
        assert!(runtime.password_attempt().1.is_some());
    }

    #[test]
    fn stale_or_closed_biometric_owner_cannot_cancel_a_newer_prompt() {
        let mut runtime = AppLockRuntime::new();
        runtime.initialize(true, Some(AppLockReason::Startup), 1);
        let old = runtime.begin_system_unlock_epoch(true, true).unwrap();
        runtime.unlock(2);
        runtime.lock(AppLockReason::Manual, 3);
        let new = runtime.begin_system_unlock_epoch(true, true).unwrap();
        runtime.release_system_unlock_epoch(old);
        assert!(runtime.is_system_unlock_in_flight());
        let stale = runtime.complete_system_unlock_epoch(old, SystemAuthUnlockResult::ok(), true, true, 4);
        assert!(!stale.ok && runtime.is_locked() && runtime.is_system_unlock_in_flight());
        runtime.release_system_unlock_epoch(new);
        assert!(!runtime.is_system_unlock_in_flight());
    }

    struct FakeAuthProvider {
        status: SystemAuthStatus,
        result: SystemAuthUnlockResult,
        prompt_calls: AtomicUsize,
    }

    impl SystemAuthProvider for FakeAuthProvider {
        fn get_status(&self) -> SystemAuthStatus {
            self.status.clone()
        }

        fn request_unlock(&self, _reason: &str) -> SystemAuthUnlockResult {
            self.prompt_calls.fetch_add(1, Ordering::SeqCst);
            self.result.clone()
        }
    }

    #[test]
    fn app_lock_runtime_state_machine_idle_and_background_hide_match_official_tests() {
        let mut rt = AppLockRuntime::new();
        let snap = rt.initialize(true, Some(AppLockReason::Startup), 1_000);
        assert!(snap.initialized && snap.locked);
        assert_eq!(snap.reason, Some(AppLockReason::Startup));
        assert_eq!(snap.version, 1);

        // Idempotent lock with same reason does not bump version
        let same = rt.lock(AppLockReason::Startup, 2_000);
        assert_eq!(same.version, 1);

        // Re-lock with a different reason advances version
        let bg = rt.lock(AppLockReason::Background, 3_000);
        assert_eq!(bg.version, 2);
        assert_eq!(bg.reason, Some(AppLockReason::Background));

        // Activity while locked is ignored
        assert!(!rt.record_activity(4_000));

        // Unlock bumps version and stamps fresh activity
        let unlocked = rt.unlock(5_000);
        assert!(!unlocked.locked);
        assert_eq!(unlocked.version, 3);
        assert_eq!(unlocked.last_unlocked_at_ms, Some(5_000));
        assert_eq!(unlocked.last_activity_at_ms, Some(5_000));

        // Idle timeout: 0 ("Never") never triggers idle or background lock
        assert_eq!(rt.idle_remaining_ms(0, true, 5_000 + 3_600_000), None);
        assert!(!should_lock_on_background_hide(true, 0));
        assert!(!rt.set_locked(AppLockReason::Background, true, 0, 6_000));
        assert!(!rt.is_locked());

        // Idle timeout 5 min triggers at >= 300_000ms
        assert_eq!(rt.idle_remaining_ms(5, true, 5_000 + 299_999), Some(1));
        assert_eq!(rt.idle_remaining_ms(5, true, 5_000 + 300_000), Some(0));

        // Activity resets idle window
        assert!(rt.record_activity(250_000));
        assert_eq!(rt.idle_remaining_ms(5, true, 5_000 + 300_000), Some(245_000));

        // setLocked refuses when not configured
        assert!(!rt.set_locked(AppLockReason::Manual, false, 15, 300_000));
        assert!(!rt.is_locked());

        // Exponential failure backoff: 250 -> 500 -> 1000 -> 2000 -> 2000
        assert_eq!(rt.record_password_unlock_failure(), 250);
        assert_eq!(rt.record_password_unlock_failure(), 500);
        assert_eq!(rt.record_password_unlock_failure(), 1000);
        assert_eq!(rt.record_password_unlock_failure(), 2000);
        assert_eq!(rt.record_password_unlock_failure(), 2000);
        rt.reset_password_unlock_failures();
        assert_eq!(rt.record_password_unlock_failure(), 250);
    }

    #[test]
    fn system_unlock_enable_and_epoch_guard_match_official_tests() {
        let mut rt = AppLockRuntime::new();
        rt.initialize(false, None, 1_000);

        // Enabling when currently disabled requires live prompt
        assert_eq!(
            rt.plan_set_system_unlock_enabled(true, false, true, true, false, false),
            Ok(SetSystemUnlockAction::RequireLivePrompt {
                auto_prompt_enabled: true
            })
        );
        // Toggling autoPrompt while already enabled skips re-prompt
        assert_eq!(
            rt.plan_set_system_unlock_enabled(true, true, true, false, false, false),
            Ok(SetSystemUnlockAction::UpdateAutoPromptOnly {
                auto_prompt_enabled: false
            })
        );

        let provider = FakeAuthProvider {
            status: normalize_system_auth_status(true, true, None, SystemAuthPlatform::Darwin),
            result: SystemAuthUnlockResult::ok(),
            prompt_calls: AtomicUsize::new(0),
        };
        assert!(AppLockRuntime::confirm_enable_system_unlock(&provider).is_ok());
        assert_eq!(provider.prompt_calls.load(Ordering::SeqCst), 1);

        // Lock with idle -> capture epoch -> re-lock with background advances version -> stale prompt rejected!
        rt.lock(AppLockReason::Idle, 2_000);
        // Disabling while locked without password returns Locked
        assert_eq!(
            rt.plan_set_system_unlock_enabled(true, true, false, false, false, false),
            Err(SystemAuthError::Locked)
        );
        assert_eq!(
            rt.plan_set_system_unlock_enabled(true, true, false, false, true, false),
            Err(SystemAuthError::Incorrect)
        );
        assert_eq!(
            rt.plan_set_system_unlock_enabled(true, true, false, false, true, true),
            Ok(SetSystemUnlockAction::Disable)
        );

        let epoch = rt.begin_system_unlock_epoch(true, true).unwrap();
        assert!(rt.is_system_unlock_in_flight());
        // Duplicate call while in-flight coalesces to same epoch
        assert_eq!(rt.begin_system_unlock_epoch(true, true), Ok(epoch));

        // Re-lock with different reason advances version mid-prompt
        rt.lock(AppLockReason::Background, 3_000);
        let stale = rt.complete_system_unlock_epoch(
            epoch,
            SystemAuthUnlockResult::ok(),
            true,
            true,
            4_000,
        );
        assert_eq!(stale, SystemAuthUnlockResult::err(SystemAuthError::NotLocked));
        assert!(rt.is_locked(), "stale biometric epoch must not unlock newer lock");

        // Fresh prompt disabled mid-prompt is rejected
        let epoch2 = rt.begin_system_unlock_epoch(true, true).unwrap();
        let disabled = rt.complete_system_unlock_epoch(
            epoch2,
            SystemAuthUnlockResult::ok(),
            true,
            false,
            5_000,
        );
        assert_eq!(disabled, SystemAuthUnlockResult::err(SystemAuthError::Disabled));
        assert!(rt.is_locked());

        // Cancelled prompt preserves locked state
        let epoch3 = rt.begin_system_unlock_epoch(true, true).unwrap();
        let cancelled = rt.complete_system_unlock_epoch(
            epoch3,
            SystemAuthUnlockResult::err(SystemAuthError::Cancelled),
            true,
            true,
            6_000,
        );
        assert_eq!(cancelled, SystemAuthUnlockResult::err(SystemAuthError::Cancelled));
        assert!(rt.is_locked());

        // Valid matching epoch unlocks runtime
        let epoch4 = rt.begin_system_unlock_epoch(true, true).unwrap();
        let ok = rt.complete_system_unlock_epoch(
            epoch4,
            SystemAuthUnlockResult::ok(),
            true,
            true,
            7_000,
        );
        assert_eq!(ok, SystemAuthUnlockResult::ok());
        assert!(!rt.is_locked());
    }
}
