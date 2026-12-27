//! Host-only execution. The UI resolves a user-selected handle to an existing
//! SSH config. No plugin can supply an endpoint or receive connection options.
use crate::ssh::{
    HostKeyStore, SshClientConnection, bounded_exec::BoundedExecOptions, pool::LeaseKind,
};
use crate::types::{SshConnectConfig, TransportEvent};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

static GLOBAL: Semaphore = Semaphore::const_new(64);
pub(super) struct MonitorOperations(Semaphore);

#[cfg(test)]
mod shared_session;

impl super::HostBindings {
    /// Recheck the binding when the scheduled task starts. Revocation must
    /// interrupt just this command even when the pooled SSH session is shared.
    pub async fn execute_host(
        &self,
        config: SshConnectConfig,
        store: Arc<dyn HostKeyStore>,
        args: &Value,
        cancellation: &CancellationToken,
    ) -> Result<Value, &'static str> {
        let revoked = args["hostBindingToken"]
            .as_str()
            .and_then(|token| self.watch_host(token))
            .ok_or("Host binding revoked")?;
        let stop = cancellation.child_token();
        let exec = self.operations.execute(config, store, args, stop.clone());
        tokio::pin!(exec);
        tokio::select! {
            biased;
            _ = revoked.cancelled() => {
                stop.cancel();
                // Let bounded_exec close its channel before releasing the lease.
                let _ = exec.await;
                Err("Host binding revoked")
            }
            result = &mut exec => result,
        }
    }
}

impl Default for MonitorOperations {
    fn default() -> Self {
        Self(Semaphore::new(16))
    }
}

impl MonitorOperations {
    pub async fn execute(
        &self,
        config: SshConnectConfig,
        store: Arc<dyn HostKeyStore>,
        args: &Value,
        stop: CancellationToken,
    ) -> Result<Value, &'static str> {
        // An explicitly single-channel host must never receive a plugin dial.
        // Keep the post-connect check for devices recognized only by banner.
        if config.single_channel_ssh {
            return Err("SSH channel unavailable");
        }
        if stop.is_cancelled() {
            return Err("Cancelled");
        }
        let _runtime = self.0.try_acquire().map_err(|_| "Monitor busy")?;
        let _global = GLOBAL.try_acquire().map_err(|_| "Monitor busy")?;
        let command = args["command"]
            .as_str()
            .filter(|s| !s.is_empty() && !s.contains('\0') && s.len() <= 8192)
            .ok_or("Invalid command")?;
        let timeout = Duration::from_millis(
            args["timeoutMs"]
                .as_u64()
                .unwrap_or(10000)
                .clamp(1000, 30000),
        );
        let max = args["maxOutputBytes"]
            .as_u64()
            .unwrap_or(262144)
            .clamp(1024, 1048576) as usize;
        let started = Instant::now();
        let known = store.records_for_reuse();
        let (tx, rx) = async_channel::bounded(32);
        let cancel = stop.child_token();
        let _drop = cancel.clone().drop_guard();
        let dial = SshClientConnection::connect_or_reuse_leased(
            &config,
            store,
            &known,
            tx,
            false,
            LeaseKind::Monitor,
            format!("monitor-{}", uuid::Uuid::new_v4()),
            Some(cancel.clone()),
        );
        tokio::pin!(dial);
        let timer = tokio::time::sleep(timeout);
        tokio::pin!(timer);
        let (conn, _lease) = loop {
            tokio::select! {
                biased;
                _=stop.cancelled()=>return Err("Cancelled"),
                _=&mut timer=>return Err("SSH connection timed out"),
                result=&mut dial=>break result.map_err(|_|"SSH connection failed")?,
                Ok(event)=rx.recv()=>if matches!(event,TransportEvent::Prompt(_)){
                    return Err("Open this host in a terminal to complete SSH verification first");
                }
            }
        };
        if conn.is_single_channel() || stop.is_cancelled() {
            return Err("SSH channel unavailable");
        }
        let latency = conn
            .transport_ping_ms(Duration::from_millis(350))
            .await
            .map(|v| v.round() as u64);
        let remaining = timeout
            .checked_sub(started.elapsed())
            .ok_or("SSH command timed out")?;
        // On cancellation close only this channel, never an interactive terminal.
        let options = BoundedExecOptions {
            opening_timeout: remaining,
            run_timeout: remaining,
            max_output_bytes: max,
            invalidate_on_open_timeout: false,
            invalidate_transport_on_abort: false,
            cancel: Some(cancel.clone()),
            ..Default::default()
        };
        let exec = conn.exec_bounded_detailed(command, options);
        tokio::pin!(exec);
        let output=tokio::select!{
            result=&mut exec=>result,
            _=&mut timer=>{cancel.cancel(); let _=tokio::time::timeout(Duration::from_millis(500),&mut exec).await;return Err("SSH command timed out");}
        }.map_err(|e|match e.code {
            crate::ssh::bounded_exec::CODE_EXEC_OUTPUT_LIMIT=>"SSH command output exceeded limit",
            _ if e.is_timeout=>"SSH command timed out",
            _ if e.is_abort=>"Cancelled",_=>"SSH command failed"
        })?;
        if stop.is_cancelled() {
            return Err("Cancelled");
        }
        Ok(
            json!({"stdout":output.stdout,"stderr":output.stderr,"exitCode":output.exit_code,"truncated":false,
            "durationMs":started.elapsed().as_millis() as u64,"latencyMs":latency,"responseLatencyMs":null}),
        )
    }
}

mod heartbeat;
pub(super) use heartbeat::probe;

#[cfg(test)]
mod heartbeat_tests;
