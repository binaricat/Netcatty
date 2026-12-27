//! A session owns its opening identity. Never persist or log it. Stream the
//! typed connection parameters into the digest without a plaintext JSON buffer.
use super::*;
use sha2::{Digest, Sha256};

#[cfg(test)]
mod tests;

struct Fingerprint(Sha256);

impl std::io::Write for Fingerprint {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn normalize_ssh(config: &mut SshConnectConfig) {
    config.session_id.clear();
    config.cols = 0;
    config.rows = 0;
    for key in &mut config.keys {
        key.label.clear();
    }
    for hop in &mut config.jump_chain {
        normalize_ssh(hop);
    }
}

pub(crate) fn opening_identity(spec: &TerminalLaunchSpec) -> Option<[u8; 32]> {
    use TerminalLaunchSpec::*;
    let mut digest = Fingerprint(Sha256::new());
    serde_json::to_writer(&mut digest, spec.protocol_badge()).ok()?;
    // Ignore dimensions and generated session IDs, including the SSH
    // handshake and jump chain. Keep argument boundaries and auth material.
    match spec.with_session_id(String::new()) {
        Local(c) => serde_json::to_writer(
            &mut digest,
            &(c.program, c.args, c.cwd, c.env, c.ssh_input_compatibility),
        ),
        Ssh(mut c) => {
            normalize_ssh(&mut c);
            serde_json::to_writer(&mut digest, &c)
        }
        Telnet(c) => {
            serde_json::to_writer(&mut digest, &(c.hostname, c.port, c.username, c.password))
        }
        Serial(c) => serde_json::to_writer(&mut digest, &c),
        Mosh(mut c) => {
            c.rows = 0;
            c.cols = 0;
            if let Some(ssh) = c.ssh.as_mut() {
                normalize_ssh(ssh);
            }
            serde_json::to_writer(&mut digest, &c)
        }
        EternalTerminal(mut c) => {
            c.rows = 0;
            c.cols = 0;
            if let Some(ssh) = c.ssh.as_mut() {
                normalize_ssh(ssh);
            }
            serde_json::to_writer(&mut digest, &c)
        }
        Plugin(p) => serde_json::to_writer(&mut digest, &(p.hostname, p.config.as_ref())),
    }
    .ok()?;
    Some(digest.0.finalize().into())
}

impl TerminalSessionManager {
    pub(crate) fn matching_host_status(
        &self,
        id: &str,
        host_id: &str,
        identity: &[u8; 32],
        external: bool,
        cx: &App,
    ) -> Option<TermSessionStatus> {
        let entry = self.sessions.get(id)?;
        let session = entry.entity.read(cx);
        if entry.manually_stopped
            || session.restore_disconnected
            || session.is_external_mcp_owned() != external
            || session.host_id.as_deref() != Some(host_id)
            || entry.opening_identity.as_ref() != Some(identity)
        {
            return None;
        }
        Some(session.status)
    }
}
