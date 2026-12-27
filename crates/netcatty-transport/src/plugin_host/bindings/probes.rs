//! Independent heartbeat limits, matching Electron HostCapabilitiesService.
//! Each QuickJS runtime owns its HostBindings. SSH execution has a separate budget.
use super::HostBindings;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

pub(super) const PER_RUNTIME: usize = 12;
static GLOBAL: Semaphore = Semaphore::const_new(48);
const BUSY: &str = "Too many concurrent host probes";

impl HostBindings {
    /// The UI validates the saved endpoint before scheduling. Check authority
    /// again here and never queue an excess heartbeat behind a stale one.
    pub async fn probe_host(
        &self,
        token: &str,
        hostname: String,
        port: u16,
        protocol: &'static str,
        ms: u64,
        cancellation: &CancellationToken,
    ) -> Result<serde_json::Value, &'static str> {
        if cancellation.is_cancelled() || self.stop.is_cancelled() {
            return Err("Cancelled");
        }
        let revoked = self.watch_host(token).ok_or("Host binding revoked")?;
        let _runtime = self.probe_slots.try_acquire().map_err(|_| BUSY)?;
        let _global = GLOBAL.try_acquire().map_err(|_| BUSY)?;
        tokio::select! {
            biased;
            _ = self.stop.cancelled() => Err("Cancelled"),
            _ = revoked.cancelled() => Err("Host binding revoked"),
            result = super::super::monitor::probe(
                hostname, port, protocol, ms, cancellation.clone(),
            ) => result,
        }
    }
}

#[cfg(test)]
#[path = "probe_tests.rs"]
mod tests;
