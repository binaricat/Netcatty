//! SFTP authenticated channel registry & adoption (`openConnection.cjs:830-958`,
//! `11c1-134`, `11c1-173`, `11c1-178`).
//!
//! Allows single-channel SSH bastions and sudo-elevated SFTP sessions (whose underlying
//! channel cannot be pooled as a fresh subsystem channel) to be safely adopted as
//! lease-pinned aliases without dropping the sole channel or downgrading sudo rights.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use bytes::Bytes;
use parking_lot::RwLock;
use tokio_util::sync::CancellationToken;

use crate::scp_protocol::{ArchiveCreateOptions, ArchiveCreateResult, FileProtocolPreference};
use crate::sftp::{
    channel_alias_lease_id, ActiveFileProtocol, SftpOpenOptions, SftpTransferSessionLeaseStore,
};
use crate::ssh::pool::{build_channel_adoption_key, build_endpoint_key, normalize_endpoint, PoolEndpointInput};
use crate::ssh::SshClientConnection;
use crate::traits::SftpSession;
use crate::types::{KnownHostRecord, SftpEntry, TransportError};

/// Metadata describing an open adoptable SFTP/SCP channel owner.
#[derive(Clone)]
pub struct AdoptableSftpOwner {
    pub owner_id: String,
    pub session: Arc<dyn SftpSession>,
    pub endpoint_key: String,
    pub channel_adoption_key: String,
    pub single_channel_ssh: bool,
    pub sudo_mode: bool,
    pub protocol: ActiveFileProtocol,
    pub accepted_host_keys: Vec<KnownHostRecord>,
    pub disposed: Arc<AtomicBool>,
    pub is_alias: bool,
    pub transport_managed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdoptedChannelInfo {
    pub sftp_id: String,
    pub owner_id: String,
    pub protocol: ActiveFileProtocol,
}

#[derive(Default)]
pub struct SftpChannelRegistry {
    owners: RwLock<HashMap<String, AdoptableSftpOwner>>,
}

static GLOBAL_CHANNEL_REGISTRY: OnceLock<Arc<SftpChannelRegistry>> = OnceLock::new();

pub fn global_sftp_channel_registry() -> &'static Arc<SftpChannelRegistry> {
    GLOBAL_CHANNEL_REGISTRY.get_or_init(|| Arc::new(SftpChannelRegistry::default()))
}

impl SftpChannelRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_owner(&self, owner: AdoptableSftpOwner) {
        self.owners.write().insert(owner.owner_id.clone(), owner);
    }

    pub fn get(&self, id: &str) -> Option<AdoptableSftpOwner> {
        self.owners.read().get(id).cloned()
    }

    pub fn mark_disposed(&self, id: &str) {
        if let Some(entry) = self.owners.read().get(id) {
            entry.disposed.store(true, Ordering::SeqCst);
        }
    }

    pub fn remove(&self, id: &str) -> Option<AdoptableSftpOwner> {
        self.owners.write().remove(id)
    }

    /// Close an owner if no lease (transfer or alias) pins it; otherwise mark it
    /// soft-closed so the final releasing alias/transfer completes the hard close.
    pub async fn close_owner(
        &self,
        lease_store: &SftpTransferSessionLeaseStore,
        owner_id: &str,
    ) -> Result<(), TransportError> {
        self.mark_disposed(owner_id);
        if lease_store.mark_soft_closed(owner_id) {
            return Ok(());
        }
        lease_store.clear(owner_id);
        if let Some(removed) = self.remove(owner_id) {
            if !removed.is_alias {
                removed.session.close().await?;
            }
        }
        Ok(())
    }
}

/// Check whether every hop requiring host-key verification still has its
/// session-accepted host key trusted in `request.known_hosts` (`openConnection.cjs:855-882`).
pub fn accepted_host_keys_still_trusted(
    accepted_host_keys: &[KnownHostRecord],
    request: &PoolEndpointInput,
) -> bool {
    let mut hops: Vec<&PoolEndpointInput> = Vec::with_capacity(1 + request.jump_hosts.len());
    hops.push(request);
    for jump in &request.jump_hosts {
        hops.push(jump);
    }

    hops.iter().all(|hop| {
        if !hop.verify_host_keys {
            return true;
        }
        let hop_host = hop.hostname.trim().to_ascii_lowercase();
        let hop_port = if hop.port == 0 { 22 } else { hop.port };
        accepted_host_keys.iter().any(|accepted| {
            let acc_host = accepted.hostname.trim().to_ascii_lowercase();
            let acc_port = if accepted.port == 0 { 22 } else { accepted.port };
            acc_host == hop_host
                && acc_port == hop_port
                && request.known_hosts.iter().any(|kh| {
                    let kh_host = kh.hostname.trim().to_ascii_lowercase();
                    let kh_port = if kh.port == 0 { 22 } else { kh.port };
                    kh_host == acc_host
                        && kh_port == acc_port
                        && kh.key_type == accepted.key_type
                        && kh.fingerprint_sha256 == accepted.fingerprint_sha256
                })
        })
    })
}

/// Enforce protocol + sudo contract equality (`openConnection.cjs:884-892`).
pub fn channel_contract_matches(options: &SftpOpenOptions, owner_sudo: bool, owner_proto: ActiveFileProtocol) -> bool {
    if options.sudo != owner_sudo {
        return false;
    }
    match options.protocol {
        FileProtocolPreference::Auto => true,
        FileProtocolPreference::Sftp => owner_proto == ActiveFileProtocol::Sftp,
        FileProtocolPreference::Scp => owner_proto == ActiveFileProtocol::Scp,
    }
}

fn is_owner_live(owner: &AdoptableSftpOwner) -> bool {
    if owner.disposed.load(Ordering::Acquire) {
        return false;
    }
    !owner
        .session
        .ssh_connection()
        .is_some_and(|conn| conn.is_disconnected())
}

/// Lease-pinned alias wrapping an owner `SftpSession`. Closing the alias drops only the
/// alias registration and releases its lease on the owner; the owner's underlying channel
/// is hard-closed only once the owner itself was soft-closed and this was the last lease.
pub struct AdoptedSftpSession {
    info: AdoptedChannelInfo,
    owner_session: Arc<dyn SftpSession>,
    registry: Arc<SftpChannelRegistry>,
    lease_store: Arc<SftpTransferSessionLeaseStore>,
    closed: AtomicBool,
}

impl AdoptedSftpSession {
    pub fn info(&self) -> &AdoptedChannelInfo {
        &self.info
    }
}

#[async_trait]
impl SftpSession for AdoptedSftpSession {
    fn pipelined_writer(&self) -> Option<&crate::sftp::RusshSftpSession> {
        self.owner_session.pipelined_writer()
    }

    fn ssh_connection(&self) -> Option<Arc<SshClientConnection>> {
        self.owner_session.ssh_connection()
    }

    async fn home_dir(&self) -> Result<String, TransportError> {
        self.owner_session.home_dir().await
    }

    async fn realpath(&self, path: &str) -> Result<String, TransportError> {
        self.owner_session.realpath(path).await
    }

    async fn list(&self, path: &str) -> Result<Vec<SftpEntry>, TransportError> {
        self.owner_session.list(path).await
    }

    async fn stat(&self, path: &str) -> Result<SftpEntry, TransportError> {
        self.owner_session.stat(path).await
    }

    async fn lstat(&self, path: &str) -> Result<SftpEntry, TransportError> {
        self.owner_session.lstat(path).await
    }

    async fn download_stat(&self, path: &str) -> Result<(SftpEntry, Option<u64>), TransportError> {
        self.owner_session.download_stat(path).await
    }

    /// Preserve the link node and unknown file lengths for folder merge decisions.
    async fn lstat_with_size(&self, path: &str) -> Result<(SftpEntry, Option<u64>), TransportError> {
        self.owner_session.lstat_with_size(path).await
    }

    async fn read_stream(
        &self,
        path: &str,
        offset: u64,
        chunk_tx: async_channel::Sender<Bytes>,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        self.owner_session
            .read_stream(path, offset, chunk_tx, cancel)
            .await
    }

    async fn write_stream(
        &self,
        path: &str,
        offset: u64,
        chunk_rx: async_channel::Receiver<Bytes>,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        self.owner_session
            .write_stream(path, offset, chunk_rx, cancel)
            .await
    }

    async fn write_stream_sized(
        &self,
        path: &str,
        offset: u64,
        expected_size: Option<u64>,
        chunk_rx: async_channel::Receiver<Bytes>,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        self.owner_session
            .write_stream_sized(path, offset, expected_size, chunk_rx, cancel)
            .await
    }

    async fn create_empty_file(&self, path: &str, overwrite: bool) -> Result<(), TransportError> {
        self.owner_session.create_empty_file(path, overwrite).await
    }

    async fn mkdir(&self, path: &str) -> Result<(), TransportError> {
        self.owner_session.mkdir(path).await
    }

    async fn delete(&self, path: &str, recursive: bool) -> Result<(), TransportError> {
        self.owner_session.delete(path, recursive).await
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), TransportError> {
        self.owner_session.rename(from, to).await
    }

    async fn try_atomic_file_replace(&self, from: &str, to: &str) -> Result<bool, TransportError> {
        self.owner_session.try_atomic_file_replace(from, to).await
    }

    async fn rename_no_replace(&self, from: &str, to: &str) -> Result<(), TransportError> {
        self.owner_session.rename_no_replace(from, to).await
    }

    async fn publish_new_file(
        &self,
        staged: &str,
        target: &str,
    ) -> Result<Option<String>, TransportError> {
        self.owner_session.publish_new_file(staged, target).await
    }

    async fn chmod(&self, path: &str, mode: u32) -> Result<(), TransportError> {
        self.owner_session.chmod(path, mode).await
    }

    async fn create_archive_checked(
        &self,
        options: &ArchiveCreateOptions,
    ) -> Result<ArchiveCreateResult, TransportError> {
        self.owner_session.create_archive_checked(options).await
    }

    async fn extract_archive(&self, archive_path: &str, dest_dir: &str) -> Result<(), TransportError> {
        self.owner_session
            .extract_archive(archive_path, dest_dir)
            .await
    }

    async fn close(&self) -> Result<(), TransportError> {
        if self.closed.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.registry.mark_disposed(&self.info.sftp_id);
        self.registry.remove(&self.info.sftp_id);

        let lease_id = channel_alias_lease_id(&self.info.sftp_id);
        let release = self.lease_store.release(&self.info.owner_id, &lease_id);
        if release.should_hard_close {
            if let Some(token) = self.lease_store.pending_hard_close_token(&self.info.owner_id) {
                if self.lease_store.commit_hard_close(&self.info.owner_id, token) {
                    if let Some(owner) = self.registry.remove(&self.info.owner_id) {
                        owner.session.close().await?;
                    } else {
                        self.owner_session.close().await?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Find and adopt an already-authenticated single-channel or sudo SFTP owner matching
/// `endpoint`, creating a lease-pinned `AdoptedSftpSession` (`openConnection.cjs:894-958`).
pub fn adopt_authenticated_sftp_channel(
    registry: &Arc<SftpChannelRegistry>,
    lease_store: &Arc<SftpTransferSessionLeaseStore>,
    endpoint: &PoolEndpointInput,
    conn_id: &str,
    options: &SftpOpenOptions,
) -> Result<Option<(Arc<AdoptedSftpSession>, AdoptedChannelInfo)>, TransportError> {
    if options.sudo && options.protocol == FileProtocolPreference::Scp {
        return Err(TransportError::Protocol(
            "Sudo Mode is not supported with File Protocol set to SCP. Disable Sudo Mode or use Auto/SFTP."
                .into(),
        ));
    }

    let Some(requested_adoption_key) = build_channel_adoption_key(endpoint) else {
        return Ok(None);
    };
    let requested_endpoint_key = normalize_endpoint(endpoint).map(|ep| build_endpoint_key(&ep));

    let candidate = {
        let owners = registry.owners.read();
        owners.values().find(|owner| {
            if owner.is_alias || owner.transport_managed {
                return false;
            }
            if !owner.single_channel_ssh && !owner.sudo_mode {
                return false;
            }
            if !is_owner_live(owner) {
                return false;
            }
            let key_matches = if owner.channel_adoption_key.is_empty() {
                requested_endpoint_key
                    .as_deref()
                    .is_some_and(|k| k == owner.endpoint_key)
            } else {
                owner.channel_adoption_key == requested_adoption_key
            };
            if !key_matches {
                return false;
            }
            if !accepted_host_keys_still_trusted(&owner.accepted_host_keys, endpoint) {
                return false;
            }
            channel_contract_matches(options, owner.sudo_mode, owner.protocol)
        })
        .cloned()
    };

    let Some(owner) = candidate else {
        return Ok(None);
    };

    let alias_id = if conn_id == owner.owner_id {
        format!("{}:reconnect:{}", owner.owner_id, uuid::Uuid::new_v4())
    } else {
        conn_id.to_owned()
    };
    let lease_id = channel_alias_lease_id(&alias_id);
    if !lease_store.acquire(&owner.owner_id, &lease_id) {
        return Ok(None);
    }

    let info = AdoptedChannelInfo {
        sftp_id: alias_id.clone(),
        owner_id: owner.owner_id.clone(),
        protocol: owner.protocol,
    };

    let alias_session = Arc::new(AdoptedSftpSession {
        info: info.clone(),
        owner_session: Arc::clone(&owner.session),
        registry: Arc::clone(registry),
        lease_store: Arc::clone(lease_store),
        closed: AtomicBool::new(false),
    });

    registry.register_owner(AdoptableSftpOwner {
        owner_id: alias_id,
        session: alias_session.clone(),
        endpoint_key: owner.endpoint_key,
        channel_adoption_key: owner.channel_adoption_key,
        single_channel_ssh: true,
        sudo_mode: owner.sudo_mode,
        protocol: owner.protocol,
        accepted_host_keys: owner.accepted_host_keys,
        disposed: Arc::new(AtomicBool::new(false)),
        is_alias: true,
        transport_managed: false,
    });

    Ok(Some((alias_session, info)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sftp::LocalFsSession;
    use std::sync::atomic::AtomicUsize;

    struct CountingSession {
        inner: LocalFsSession,
        closes: Arc<AtomicUsize>,
    }

    #[async_trait]
    impl SftpSession for CountingSession {
        async fn home_dir(&self) -> Result<String, TransportError> {
            self.inner.home_dir().await
        }
        async fn realpath(&self, p: &str) -> Result<String, TransportError> {
            self.inner.realpath(p).await
        }
        async fn list(&self, p: &str) -> Result<Vec<SftpEntry>, TransportError> {
            self.inner.list(p).await
        }
        async fn stat(&self, p: &str) -> Result<SftpEntry, TransportError> {
            self.inner.stat(p).await
        }
        async fn lstat(&self, p: &str) -> Result<SftpEntry, TransportError> {
            self.inner.lstat(p).await
        }
        async fn read_stream(
            &self,
            p: &str,
            o: u64,
            tx: async_channel::Sender<Bytes>,
            c: CancellationToken,
        ) -> Result<u64, TransportError> {
            self.inner.read_stream(p, o, tx, c).await
        }
        async fn write_stream(
            &self,
            p: &str,
            o: u64,
            rx: async_channel::Receiver<Bytes>,
            c: CancellationToken,
        ) -> Result<u64, TransportError> {
            self.inner.write_stream(p, o, rx, c).await
        }
        async fn create_empty_file(&self, p: &str, ow: bool) -> Result<(), TransportError> {
            self.inner.create_empty_file(p, ow).await
        }
        async fn mkdir(&self, p: &str) -> Result<(), TransportError> {
            self.inner.mkdir(p).await
        }
        async fn delete(&self, p: &str, r: bool) -> Result<(), TransportError> {
            self.inner.delete(p, r).await
        }
        async fn rename(&self, f: &str, t: &str) -> Result<(), TransportError> {
            self.inner.rename(f, t).await
        }
        async fn chmod(&self, p: &str, m: u32) -> Result<(), TransportError> {
            self.inner.chmod(p, m).await
        }
        async fn create_archive_checked(
            &self,
            o: &ArchiveCreateOptions,
        ) -> Result<ArchiveCreateResult, TransportError> {
            self.inner.create_archive_checked(o).await
        }
        async fn extract_archive(&self, a: &str, d: &str) -> Result<(), TransportError> {
            self.inner.extract_archive(a, d).await
        }
        async fn close(&self) -> Result<(), TransportError> {
            self.closes.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    #[tokio::test]
    async fn adopt_authenticated_sftp_channel_guards_contracts_trust_and_soft_close_leases() {
        let registry = Arc::new(SftpChannelRegistry::new());
        let lease_store = Arc::new(SftpTransferSessionLeaseStore::new());
        let closes = Arc::new(AtomicUsize::new(0));

        let trusted_key = KnownHostRecord {
            hostname: "bastion.example.com".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
            fingerprint_sha256: "SHA256:trusted".into(),
            public_key_openssh: "ssh-ed25519 AAAA".into(),
        };
        let ep = PoolEndpointInput {
            host_id: "h1".into(),
            hostname: "bastion.example.com".into(),
            port: 22,
            username: "ops".into(),
            protocol: "ssh".into(),
            single_channel_ssh: true,
            sftp_sudo: true,
            verify_host_keys: true,
            known_hosts: vec![trusted_key.clone()],
            ..Default::default()
        };

        let adoption_key = build_channel_adoption_key(&ep).unwrap();
        let owner = AdoptableSftpOwner {
            owner_id: "pane-1".into(),
            session: Arc::new(CountingSession {
                inner: LocalFsSession::new(None),
                closes: Arc::clone(&closes),
            }),
            endpoint_key: build_endpoint_key(&normalize_endpoint(&ep).unwrap()),
            channel_adoption_key: adoption_key,
            single_channel_ssh: true,
            sudo_mode: true,
            protocol: ActiveFileProtocol::Sftp,
            accepted_host_keys: vec![trusted_key],
            disposed: Arc::new(AtomicBool::new(false)),
            is_alias: false,
            transport_managed: false,
        };
        registry.register_owner(owner);

        // {sudo: true, protocol: Scp} must error immediately
        assert!(adopt_authenticated_sftp_channel(
            &registry,
            &lease_store,
            &ep,
            "pane-2",
            &SftpOpenOptions {
                sudo: true,
                protocol: FileProtocolPreference::Scp,
                ..Default::default()
            }
        )
        .is_err());

        // Non-sudo request must NOT adopt a sudo owner
        assert!(adopt_authenticated_sftp_channel(
            &registry,
            &lease_store,
            &ep,
            "pane-2",
            &SftpOpenOptions {
                sudo: false,
                ..Default::default()
            }
        )
        .unwrap()
        .is_none());

        // Revoked known host key must block adoption
        let mut revoked_ep = ep.clone();
        revoked_ep.known_hosts.clear();
        assert!(adopt_authenticated_sftp_channel(
            &registry,
            &lease_store,
            &revoked_ep,
            "pane-2",
            &SftpOpenOptions {
                sudo: true,
                ..Default::default()
            }
        )
        .unwrap()
        .is_none());

        // Reconnect using same ID as owner mints non-colliding `:reconnect:` alias
        let (alias, info) = adopt_authenticated_sftp_channel(
            &registry,
            &lease_store,
            &ep,
            "pane-1",
            &SftpOpenOptions {
                sudo: true,
                ..Default::default()
            },
        )
        .unwrap()
        .expect("should adopt matching single-channel sudo channel");
        assert!(info.sftp_id.starts_with("pane-1:reconnect:"));
        assert!(lease_store.is_held("pane-1"));

        // Closing owner while alias holds lease must soft-close without shutting down underlying channel
        registry.close_owner(&lease_store, "pane-1").await.unwrap();
        assert_eq!(closes.load(Ordering::SeqCst), 0);
        assert!(lease_store.is_soft_closed("pane-1"));

        // Closing the alias releases final lease and hard-closes underlying channel once
        alias.close().await.unwrap();
        alias.close().await.unwrap();
        assert_eq!(closes.load(Ordering::SeqCst), 1);
    }
}
