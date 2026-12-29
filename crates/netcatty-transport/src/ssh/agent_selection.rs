//! Match the selected authorized_keys blobs independently of comments and labels.
use super::*;
use russh::keys::agent::AgentIdentity;
use std::collections::HashSet;

#[cfg(target_os = "macos")]
pub(super) async fn load_keychain_identities(
    config: &SshConnectConfig,
    socket: &std::path::Path,
    loaded: &[AgentIdentity],
) -> bool {
    // Adding an identity sends private material. A host-supplied socket or a
    // discovered third-party agent must not receive it just by being reachable.
    if !config.use_ssh_agent
        || config.add_keys_to_agent != Some(true)
        || config.use_keychain != Some(true)
        || std::env::var_os("SSH_AUTH_SOCK").as_deref() != Some(socket.as_os_str())
    {
        return false;
    }
    let mut added = false;
    for key in &config.keys {
        let Some(path) = key.private_key_path.as_ref().and_then(|p| {
            agent_socket::identity_path(p, &config.hostname, config.port, &config.username)
        }) else {
            continue;
        };
        if !tokio::fs::metadata(&path).await.is_ok_and(|m| m.is_file()) {
            continue;
        }
        let Ok(bytes) = tokio::fs::read(&path).await else {
            continue;
        };
        let bytes = Zeroizing::new(bytes);
        let Ok(private) = ssh_key::PrivateKey::from_openssh(&bytes[..]) else {
            continue;
        };
        if !private.is_encrypted()
            || loaded
                .iter()
                .any(|id| id.public_key().key_data() == private.public_key().key_data())
        {
            continue;
        }
        // Apple's --apple-load-keychain enumerates the whole account even with
        // path arguments. Use one file per process, no companion certificate,
        // no cached passphrase from another file and no interactive enrollment.
        let mut cmd = tokio::process::Command::new("/usr/bin/ssh-add");
        cmd.args(["-k", "--apple-use-keychain"])
            .arg(path)
            .env_clear()
            .env("SSH_AUTH_SOCK", socket)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env("SSH_ASKPASS", "/usr/bin/false")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        if let Ok(Ok(status)) = tokio::time::timeout(Duration::from_secs(5), cmd.status()).await {
            added |= status.success();
        }
    }
    added
}

fn public_blob(line: &str) -> Option<Vec<u8>> {
    ssh_key::PublicKey::from_openssh(line)
        .ok()
        .and_then(|key| key.to_bytes().ok())
        .or_else(|| {
            ssh_key::Certificate::from_openssh(line)
                .ok()
                .and_then(|cert| cert.to_bytes().ok())
        })
}

pub(super) async fn selected_blobs(config: &SshConnectConfig) -> HashSet<Vec<u8>> {
    let mut blobs: HashSet<_> = config
        .agent_public_keys
        .iter()
        .filter_map(|line| public_blob(line.trim()))
        .collect();
    for key in &config.keys {
        if let Some(cert) = key.certificate_openssh.as_deref().and_then(public_blob) {
            blobs.insert(cert);
        }
        if let Some(path) = &key.private_key_path {
            let Some(path) = agent_socket::identity_path(
                path, &config.hostname, config.port, &config.username,
            ) else {
                continue;
            };
            let mut public_path = path.as_os_str().to_owned();
            if !path.as_os_str().as_encoded_bytes().ends_with(b".pub") {
                public_path.push(".pub");
            }
            let public = tokio::fs::read_to_string(public_path).await.ok();
            if let Some(blob) = public.as_deref().and_then(|s| public_blob(s.trim())) {
                blobs.insert(blob);
            } else if let Ok(file) = tokio::fs::read(path).await {
                let protected = Zeroizing::new(file);
                if let Some(blob) = std::str::from_utf8(&protected)
                    .ok()
                    .and_then(|s| public_blob(s.trim()))
                {
                    blobs.insert(blob);
                } else if let Ok(private) = ssh_key::PrivateKey::from_openssh(&protected[..]) {
                    if let Ok(blob) = private.public_key().to_bytes() {
                        blobs.insert(blob);
                    }
                }
            }
        }
    }
    blobs
}

pub(super) fn matches(identity: &AgentIdentity, allowed: &HashSet<Vec<u8>>) -> bool {
    let wire = match identity {
        AgentIdentity::PublicKey { key, .. } => key.to_bytes(),
        AgentIdentity::Certificate { certificate, .. } => certificate.to_bytes(),
    };
    wire.is_ok_and(|blob| allowed.contains(&blob))
}
