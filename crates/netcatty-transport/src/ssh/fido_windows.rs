//! Load SK handles into a private, per-login user-mode agent. Never change the
//! Windows service's identity list or write the private handle to a temp file.
use super::*;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::net::windows::named_pipe::ServerOptions;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

const HELPER_PIPE: &str = "NETCATTY_FIDO_ASKPASS_PIPE";
const PREFIX: &str = r"\\.\pipe\netcatty-fido-prompt-";

/// Run from the beginning of main, before creating windows or worker threads.
pub fn run_fido_helper() -> Option<i32> {
    use std::io::{BufRead, Write};
    let name = std::env::var(HELPER_PIPE).ok()?;
    let outcome = (|| -> Option<()> {
        Uuid::parse_str(name.strip_prefix(PREFIX)?).ok()?;
        let prompt = std::env::args_os().nth(1)?;
        let mut pipe = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(name)
            .ok()?;
        writeln!(
            pipe,
            "{}",
            prompt.to_string_lossy().replace(['\r', '\n'], " ")
        )
        .ok()?;
        let mut answer = zeroize::Zeroizing::new(String::new());
        std::io::BufReader::new(pipe).read_line(&mut answer).ok()?;
        std::io::stdout()
            .write_all(answer.strip_prefix("OK:")?.as_bytes())
            .ok()
    })();
    Some(if outcome.is_some() { 0 } else { 1 })
}

fn agent_path() -> Result<PathBuf, TransportError> {
    if let Ok(value) = std::env::var("NETCATTY_SSH_AGENT_PATH") {
        if !value.trim().is_empty() {
            return Ok(value.trim().into());
        }
    }
    for (var, path) in [
        ("ProgramFiles", r"Git\usr\bin"),
        ("ProgramFiles(x86)", r"Git\usr\bin"),
        ("LOCALAPPDATA", r"Programs\Git\usr\bin"),
        ("USERPROFILE", r"scoop\apps\git\current\usr\bin"),
    ] {
        if let Some(root) = std::env::var_os(var) {
            let candidate = PathBuf::from(root).join(path).join("ssh-agent.exe");
            if candidate.is_absolute() && candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(TransportError::Auth(
        "Load the FIDO2 key into your Windows SSH agent, or install Git for Windows with OpenSSH."
            .into(),
    ))
}

fn command(binary: &Path, pipe: &str, socket: &str) -> std::io::Result<Command> {
    let mut cmd = Command::new(binary);
    cmd.kill_on_drop(true)
        .creation_flags(0x08000000)
        .env(
            "SSH_ASKPASS",
            std::env::current_exe()?
                .to_string_lossy()
                .replace('\\', "/"),
        )
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env("DISPLAY", "netcatty-fido:0")
        .env(HELPER_PIPE, pipe)
        .env("SSH_AUTH_SOCK", socket)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(cmd)
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn auth_sk_key_via_owned_agent(
    handle: &mut Handle<NetcattySshHandler>,
    config: &SshConnectConfig,
    username: &str,
    key_mat: &SshKeyMaterial,
    pem_text: &str,
    public_key: &ssh_key::PublicKey,
    certificate: Option<ssh_key::Certificate>,
    events_tx: &async_channel::Sender<TransportEvent>,
    factor: &mut NextAuthFactor,
) -> Result<bool, TransportError> {
    let agent = agent_path()?;
    let add = agent.with_file_name("ssh-add.exe");
    let dir = tempfile::Builder::new().prefix("fa-").tempdir()?;
    let socket = dir.path().join("agent.sock");
    let socket_name = socket.to_string_lossy().replace('\\', "/");
    let pipe = format!("{PREFIX}{}", Uuid::new_v4());
    let mut listener = ServerOptions::new()
        .first_pipe_instance(true)
        .reject_remote_clients(true)
        .create(&pipe)?;
    let cancel = CancellationToken::new();
    let _guard = cancel.clone().drop_guard();
    let host = config.hostname.clone();
    let key_name = key_mat.label.clone();
    let events = events_tx.clone();
    let prompt_pipe = pipe.clone();
    let stop = cancel.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = stop.cancelled() => return,
                result = listener.connect() => if result.is_err() {break;},
            }
            let Ok(next) = ServerOptions::new()
                .reject_remote_clients(true)
                .create(&prompt_pipe)
            else {
                break;
            };
            tokio::spawn(askpass::respond(
                listener,
                events.clone(),
                host.clone(),
                key_name.clone(),
                stop.clone(),
            ));
            listener = next;
        }
        stop.cancel();
    });
    let mut child = command(&agent, &pipe, &socket_name)?
        .args(["-D", "-a", &socket_name])
        .spawn()?;
    let result = async {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !socket.is_file() {
            if child.try_wait()?.is_some() || tokio::time::Instant::now() >= deadline {
                return Err(TransportError::Auth(
                    "Windows FIDO agent failed to start".into(),
                ));
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let mut add = command(&add, &pipe, &socket_name)?
            .arg("-")
            .stdin(Stdio::piped())
            .spawn()?;
        let mut input = add
            .stdin
            .take()
            .ok_or_else(|| TransportError::Io("Missing ssh-add input".into()))?;
        input
            .write_all(staged_key_text(pem_text).as_bytes())
            .await?;
        drop(input);
        if !add.wait().await?.success() {
            return Err(TransportError::Auth(
                "Could not load the FIDO2 key into the private Windows agent".into(),
            ));
        }
        let mut proxy = connect_fido_agent_proxy(
            &socket,
            events_tx.clone(),
            config.hostname.clone(),
            Some(key_mat.label.clone()),
            DEFAULT_FIDO_TOUCH_TIMEOUT,
        )
        .await?;
        let auth = if let Some(cert) = certificate {
            handle
                .authenticate_certificate_with(username, cert, None, proxy.client_mut())
                .await
        } else {
            handle
                .authenticate_publickey_with(username, public_key.clone(), None, proxy.client_mut())
                .await
        };
        if let Some(error) = proxy.take_error() {
            return Err(error.into_transport_error());
        }
        auth.map(|reply| factor.observe(&reply))
            .map_err(|error| TransportError::Auth(error.to_string()))
    };
    let outcome = tokio::select! {
        _ = cancel.cancelled() => Err(TransportError::Cancelled),
        result = tokio::time::timeout(DEFAULT_FIDO_TOUCH_TIMEOUT,result) =>
            result.unwrap_or_else(|_| Err(TransportError::Timeout("FIDO2 authentication".into()))),
    };
    let _ = child.kill().await;
    outcome
}
