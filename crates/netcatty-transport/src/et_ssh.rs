//! Session-scoped OpenSSH configuration for ET's own bootstrap processes.
use crate::roaming::BootstrapFiles;
#[cfg(unix)]
use crate::roaming::quote;
use crate::ssh::SshClientConnection;
use crate::types::*;
#[cfg(windows)]
use std::path::Path;

mod agents;

fn config_value(value: &str) -> Result<String, TransportError> {
    if value.contains(['\n', '\r', '\0']) {
        return Err(TransportError::Protocol(
            "invalid multiline SSH option".into(),
        ));
    }
    Ok(format!(
        "\"{}\"",
        value.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

pub(super) fn profile(
    files: &mut BootstrapFiles,
    index: usize,
    ssh: &SshConnectConfig,
    login_agent: Option<&str>,
    peer: &str,
    prompts: &mut Vec<(String, String)>,
) -> Result<String, TransportError> {
    if ssh.hostname.is_empty()
        || ssh.hostname.starts_with('-')
        || ssh
            .hostname
            .chars()
            .any(|c| !(c.is_alphanumeric() || "-.:_%".contains(c)))
    {
        return Err(TransportError::Protocol("invalid ET hostname".into()));
    }
    let alias = format!("netcatty-et-{index}");
    let known = files.stage(
        &format!("known-{index}"),
        &format!("{alias} {peer}\n"),
        false,
    )?;
    let strict = crate::ssh::external_host_key_policy::resolve_external_strict_host_key_checking(
        ssh.host_key_policy != HostKeyPolicy::AcceptAll,
        crate::ssh::external_host_key_policy::ExternalSshProtocol::Et,
    );
    let effective_strict = if ssh.host_key_policy == HostKeyPolicy::AcceptAll {
        strict
    } else {
        "yes"
    };
    let mut block = format!(
        "Host {}\n  User {}\n  Port {}\n  HostKeyAlias {alias}\n  StrictHostKeyChecking {effective_strict}\n  UserKnownHostsFile {}\n  GlobalKnownHostsFile none\n  KnownHostsCommand none\n  ControlMaster no\n  ControlPath none\n  LogLevel ERROR\n",
        ssh.hostname,
        config_value(&ssh.username)?,
        ssh.port,
        config_value(&known.to_string_lossy())?
    );
    let password_only = ssh.auth_method == SshAuthMethod::Password;
    let agent = ssh.use_ssh_agent && !password_only;
    if let Some(socket) = login_agent.filter(|_| agent) {
        block.push_str(&format!("  IdentityAgent {}\n", config_value(socket)?));
    } else {
        block.push_str("  IdentityAgent none\n");
    }
    if password_only {
        block.push_str("  PubkeyAuthentication no\n");
    }
    let password = ssh.password.as_deref().filter(|value| !value.is_empty());
    if let Some(password) = password {
        let path = files.stage(&format!("password-{index}"), password, false)?;
        prompts.push((
            format!("{}@{alias}'s password", ssh.username),
            path.display().to_string(),
        ));
    }
    // ET spawns a second OpenSSH client. Pin selected agent keys in each Host
    // block so the jump and destination cannot borrow one another's identities.
    let mut selected = false;
    if agent {
        for (i, public) in ssh.agent_public_keys.iter().enumerate() {
            if public.trim().is_empty() {
                continue;
            }
            let file = files.stage(&format!("selector-{index}-{i}.pub"), public, false)?;
            block.push_str(&format!("  IdentityFile {}\n", config_value(&file.to_string_lossy())?));
            selected = true;
        }
    }
    for (i, key) in ssh.keys.iter().enumerate().filter(|_| !password_only) {
        let prefix = format!("identity-{index}-{i}");
        let identity = if let Some(content) = &key.private_key_pem {
            Some(files.stage(&prefix, content, false)?)
        } else {
            key.private_key_path.clone()
        };
        if let Some(path) = identity {
            selected = true;
            block.push_str(&format!(
                "  IdentityFile {}\n",
                config_value(&path.to_string_lossy())?
            ));
            if let Some(passphrase) = &key.passphrase {
                let file = files.stage(&format!("{prefix}-passphrase"), passphrase, false)?;
                prompts.push((path.display().to_string(), file.display().to_string()));
            }
        }
        if let Some(cert) = &key.certificate_openssh {
            let path = files.stage(&format!("{prefix}-cert.pub"), cert, false)?;
            block.push_str(&format!(
                "  CertificateFile {}\n",
                config_value(&path.to_string_lossy())?
            ));
        }
    }
    let strict_key = matches!(ssh.auth_method, SshAuthMethod::Key | SshAuthMethod::Certificate);
    if strict_key && !selected {
        // Omitting IdentityFile would let OpenSSH try unrelated keys in ~/.ssh.
        block.push_str("  IdentityFile none\n");
    }
    if (strict_key && (!agent || !selected)) || (agent && ssh.identities_only) {
        block.push_str("  IdentitiesOnly yes\n");
    }
    let public_key = agent || selected;
    let preferred = match ssh.auth_method {
        SshAuthMethod::Password => Some("password,keyboard-interactive"),
        SshAuthMethod::Auto => Some("publickey,password,keyboard-interactive"),
        SshAuthMethod::KeyboardInteractive => Some("keyboard-interactive"),
        _ if public_key && password.is_some() => Some("publickey,password,keyboard-interactive"),
        _ if public_key => Some("publickey"),
        _ if password.is_some() => Some("password,keyboard-interactive"),
        _ => None,
    };
    if let Some(order) = preferred {
        block.push_str(&format!("  PreferredAuthentications {order}\n"));
    }
    if index == 0 {
        block.push_str("  KbdInteractiveAuthentication yes\n  NumberOfPasswordPrompts 1\n");
    }
    if let Some(alg) = &ssh.algorithms {
        for (name, list) in [
            ("KexAlgorithms", &alg.kex),
            ("Ciphers", &alg.cipher),
            ("MACs", &alg.hmac),
            ("HostKeyAlgorithms", &alg.server_host_key),
        ] {
            if let Some(list) = list.as_ref().filter(|l| !l.is_empty()) {
                block.push_str(&format!("  {name} {}\n", config_value(&list.join(","))?));
            }
        }
    }
    Ok(block)
}

pub(super) async fn prepare(
    files: &mut BootstrapFiles<'_>,
    cfg: &EtConfig,
    ssh: &SshConnectConfig,
    conn: &SshClientConnection,
    args: &mut Vec<String>,
    env: &mut Vec<(String, String)>,
) -> Result<(), TransportError> {
    if ssh.proxy.is_some() || ssh.jump_chain.iter().any(|h| h.proxy.is_some()) {
        return Err(TransportError::Unsupported(
            "ET requires a reachable ET server or an ET jump host when using a proxy".into(),
        ));
    }
    if ssh.jump_chain.len() > 1 {
        return Err(TransportError::Unsupported(
            "Eternal Terminal supports one jump host".into(),
        ));
    }
    let mut prompts = Vec::new();
    let dir = files.dir;
    let login_agent = agents::prepare(ssh, true, args).await?;
    let mut config = profile(files, 0, ssh, login_agent.as_deref(), &conn.peer_public_key(), &mut prompts)?;
    if let Some(jump) = ssh.jump_chain.first() {
        if jump.hostname == ssh.hostname {
            return Err(TransportError::Protocol(
                "ET requires distinct destination and jump host names".into(),
            ));
        }
        let peer = conn
            .jump_peer_public_key()
            .ok_or_else(|| TransportError::Protocol("missing verified jump host".into()))?;
        let jump_agent = agents::prepare(jump, false, args).await?;
        config.push_str(&profile(files, 1, jump, jump_agent.as_deref(), &peer, &mut prompts)?);
        args.extend([
            "--jumphost".into(),
            format!("{}@{}", jump.username, jump.hostname),
            "--jport".into(),
            cfg.jump_et_port.unwrap_or(2022).to_string(),
        ]);
    }
    let config_path = files.stage("ssh_config", &config, false)?;
    #[cfg(unix)]
    {
        // OpenSSH uses the home directory in passwd, independently of HOME. Supply the
        // same -F file to ET's SSH invocation and OpenSSH's ProxyJump subprocess.
        let search = std::env::var_os("PATH").unwrap_or_default();
        let binary = std::env::split_paths(&search)
            .map(|p| p.join("ssh"))
            .find(|p| p.is_absolute() && p.is_file())
            .ok_or_else(|| TransportError::Connect("OpenSSH could not be found".into()))?;
        let wrapper = format!(
            "#!/bin/sh\nexec {} -F {} \"$@\"\n",
            quote(&binary.to_string_lossy()),
            quote(&config_path.to_string_lossy())
        );
        files.stage("ssh", &wrapper, true)?;
        let paths = std::env::join_paths(
            std::iter::once(dir.to_path_buf()).chain(std::env::split_paths(&search)),
        )
        .map_err(|e| TransportError::Io(e.to_string()))?;
        env.push(("PATH".into(), paths.to_string_lossy().into_owned()));
        if !prompts.is_empty() {
            let prompts = prompts
                .iter()
                .map(|(pattern, file)| {
                    format!("*{}*) exec /bin/cat {} ;;\n", quote(pattern), quote(file))
                })
                .collect::<String>();
            let helper = files.stage(
                "askpass",
                &format!("#!/bin/sh\ncase \"$1\" in\n{prompts}*) exit 1 ;;\nesac\n"),
                true,
            )?;
            env.extend([
                ("SSH_ASKPASS".into(), helper.display().to_string()),
                ("SSH_ASKPASS_REQUIRE".into(), "force".into()),
                ("DISPLAY".into(), "netcatty:0".into()),
            ]);
        }
    }
    #[cfg(windows)]
    {
        let image = std::env::current_exe()?;
        let install = |name: &str| -> std::io::Result<std::path::PathBuf> {
            let target = dir.join(name);
            std::fs::hard_link(&image, &target)
                .or_else(|_| std::fs::copy(&image, &target).map(|_| ()))?;
            Ok(target)
        };
        let search = std::env::var_os("PATH").unwrap_or_default();
        let binary = std::env::split_paths(&search)
            .map(|p| p.join("ssh.exe"))
            .find(|p| p.is_absolute() && p.is_file())
            .ok_or_else(|| TransportError::Connect("Windows OpenSSH could not be found".into()))?;
        install("ssh.exe")?;
        files.stage("openssh-path", &binary.to_string_lossy(), false)?;
        let paths = std::env::join_paths(
            std::iter::once(dir.to_path_buf()).chain(std::env::split_paths(&search)),
        )
        .map_err(|e| TransportError::Io(e.to_string()))?;
        env.push(("PATH".into(), paths.to_string_lossy().into_owned()));
        env.push((
            "NETCATTY_ET_HELPER_DIR".into(),
            dir.to_string_lossy().into_owned(),
        ));
        if !prompts.is_empty() {
            let helper = install("netcatty-et-askpass.exe")?;
            let mappings =
                serde_json::to_string(&prompts).map_err(|e| TransportError::Io(e.to_string()))?;
            files.stage("askpass-map", &mappings, false)?;
            env.extend([
                ("SSH_ASKPASS".into(), helper.display().to_string()),
                ("SSH_ASKPASS_REQUIRE".into(), "force".into()),
                ("DISPLAY".into(), "netcatty:0".into()),
            ]);
        }
        let _ = config_path;
    }
    Ok(())
}

/// Called before creating any windows; ET invokes these two private copies through OpenSSH.
#[cfg(windows)]
pub fn run_helper() -> Option<i32> {
    let dir = std::path::PathBuf::from(std::env::var_os("NETCATTY_ET_HELPER_DIR")?);
    let image = std::env::current_exe().ok()?;
    if image.parent() != Some(dir.as_path()) {
        return None;
    }
    match image.file_name()?.to_str()? {
        "ssh.exe" => Some(
            (|| {
                let binary = std::fs::read_to_string(dir.join("openssh-path")).ok()?;
                std::process::Command::new(binary)
                    .arg("-F")
                    .arg(dir.join("ssh_config"))
                    .args(std::env::args_os().skip(1))
                    .status()
                    .ok()?
                    .code()
            })()
            .unwrap_or(1),
        ),
        "netcatty-et-askpass.exe" => Some(
            (|| {
                use std::io::Write;
                let prompt = std::env::args().nth(1)?.to_lowercase();
                let map = std::fs::read(dir.join("askpass-map")).ok()?;
                let entries: Vec<(String, String)> = serde_json::from_slice(&map).ok()?;
                let (_, path) = entries
                    .iter()
                    .find(|(pattern, _)| prompt.contains(&pattern.to_lowercase()))?;
                let path = Path::new(path);
                if path.parent() != Some(dir.as_path()) {
                    return None;
                }
                std::io::stdout()
                    .write_all(&std::fs::read(path).ok()?)
                    .ok()?;
                Some(0)
            })()
            .unwrap_or(1),
        ),
        _ => None,
    }
}
