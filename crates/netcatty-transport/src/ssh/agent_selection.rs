//! Match the selected authorized_keys blobs independently of comments and labels.
use super::*;
use russh::keys::agent::AgentIdentity;
use std::collections::HashSet;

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
