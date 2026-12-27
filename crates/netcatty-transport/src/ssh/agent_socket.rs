use sha1::{Digest, Sha1};
use std::io;
use std::path::PathBuf;
use std::sync::LazyLock;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

static TOKENS: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"%([%CdhijkLlnpru])").unwrap());
static BRACED_ENV: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)\}").unwrap());
static BARE_ENV: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"\$([A-Za-z_][A-Za-z0-9_]*)").unwrap());

// The socket named by an IdentityAgent environment reference is a literal
// path. Strip shell quoting without expanding tokens inside the path again.
fn env_agent_socket(value: std::ffi::OsString) -> Option<PathBuf> {
    let Some(text) = value.to_str() else {
        return Some(value.into());
    };
    let text = text.trim().trim_matches(['\'', '"']).trim();
    (!text.is_empty() && !text.eq_ignore_ascii_case("none")).then(|| PathBuf::from(text))
}

pub(super) fn endpoint(
    configured: Option<&str>,
    host: &str,
    port: u16,
    user: &str,
) -> Option<PathBuf> {
    let configured = configured.map(str::trim).filter(|s| !s.is_empty());
    let Some(value) = configured else {
        return std::env::var_os("SSH_AUTH_SOCK")
            .filter(|s| !s.is_empty())
            .map(Into::into);
    };
    let value = value.trim_matches(['\'', '"']).trim();
    if value.eq_ignore_ascii_case("none") {
        return None;
    }
    if matches!(value, "SSH_AUTH_SOCK" | "$SSH_AUTH_SOCK" | "${SSH_AUTH_SOCK}") {
        return std::env::var_os("SSH_AUTH_SOCK").and_then(env_agent_socket);
    }
    let expanded = expand_path(value, host, port, user);
    let socket = expanded.trim();
    (!socket.is_empty()).then(|| PathBuf::from(socket))
}

/// IdentityFile uses the same connection tokens as IdentityAgent but does
/// not interpret the socket-specific "none" and "SSH_AUTH_SOCK" values.
pub(super) fn identity_path(
    path: &std::path::Path,
    host: &str,
    port: u16,
    user: &str,
) -> Option<PathBuf> {
    let Some(value) = path.to_str() else {
        return Some(path.to_owned());
    };
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let path = if value.starts_with('~') || value.contains(['%', '$']) {
        let expanded = expand_path(value, host, port, user);
        if expanded.is_empty() {
            return None;
        }
        PathBuf::from(expanded)
    } else {
        PathBuf::from(value)
    };
    std::path::absolute(path).ok()
}

fn expand_path(value: &str, host: &str, port: u16, user: &str) -> String {
    let local = gethostname::gethostname().to_string_lossy().into_owned();
    let home = dirs::home_dir().unwrap_or_default();
    let home = home.to_string_lossy();
    #[cfg(unix)]
    let uid = rustix::process::getuid().as_raw().to_string();
    #[cfg(not(unix))]
    let uid = String::new();
    let port = port.to_string();
    let value = TOKENS.replace_all(value, |caps: &regex::Captures| match &caps[1] {
        "%" => "%".into(),
        "C" => format!(
            "{:x}",
            Sha1::digest(format!("{local}{host}{port}{user}").as_bytes())
        ),
        "d" => home.to_string(),
        "h" | "k" | "n" => host.to_string(),
        "i" => uid.clone(),
        "j" => String::new(),
        "L" => local.split('.').next().unwrap_or(&local).to_owned(),
        "l" => local.clone(),
        "p" => port.clone(),
        "r" => user.to_owned(),
        // Like os.userInfo(), %u names the local account. $USER below is
        // deliberately independent and may be unset in a desktop launcher.
        #[cfg(unix)]
        "u" => crate::local_account::current().1.clone()
            .unwrap_or_else(|| std::env::var("USER").unwrap_or_default()),
        #[cfg(not(unix))]
        "u" => std::env::var("USERNAME").unwrap_or_default(),
        _ => caps[0].to_owned(),
    });
    let value = if value == "~" {
        home.to_string()
    } else if value.starts_with("~/") || value.starts_with("~\\") {
        format!("{home}{}", &value[1..])
    } else {
        value.into_owned()
    };
    // Electron processes braced references first. A bare variable in the
    // resulting value expands once, without recursively evaluating its contents.
    let lookup = |c: &regex::Captures| std::env::var(&c[1]).unwrap_or_default();
    let expanded = BRACED_ENV.replace_all(&value, lookup);
    BARE_ENV.replace_all(&expanded, lookup).into_owned()
}

/// Opening a socket or pipe alone does not establish that a live SSH agent owns it.
/// Drain the entire bounded response, without retaining any key material.
async fn identity_count(
    stream: &mut (impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin),
    max_payload: u32,
) -> io::Result<u32> {
    stream.write_all(&[0, 0, 0, 1, 11]).await?; // SSH_AGENTC_REQUEST_IDENTITIES
    stream.flush().await?;
    let length = stream.read_u32().await?;
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid SSH agent identity response",
        )
    };
    if !(1..=max_payload).contains(&length) {
        return Err(invalid());
    }
    let (count, consumed) = match stream.read_u8().await? {
        5 => (0, 1), // SSH_AGENT_FAILURE also confirms the agent is responsive.
        12 if length >= 5 => (stream.read_u32().await?, 5),
        _ => return Err(invalid()),
    };
    let remaining = u64::from(length - consumed);
    if tokio::io::copy(&mut stream.take(remaining), &mut tokio::io::sink()).await? != remaining {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(count)
}

#[cfg(unix)]
async fn probe_unix(path: &std::path::Path) -> Option<u32> {
    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        let mut stream = tokio::net::UnixStream::connect(path).await?;
        identity_count(&mut stream, 1024 * 1024).await
    })
    .await
    .ok()?
    .ok()
}

#[cfg(windows)]
async fn available(path: &std::path::Path) -> bool {
    tokio::time::timeout(std::time::Duration::from_millis(1500), async {
        let mut stream = super::windows_agent::connect(path).await?;
        identity_count(&mut stream, 16 * 1024 * 1024).await
    })
    .await
    .is_ok_and(|result| result.is_ok())
}

#[cfg(target_os = "macos")]
pub(super) async fn discover_darwin(
    inherited: Vec<PathBuf>,
    home: Option<PathBuf>,
) -> Option<PathBuf> {
    let mut candidates: Vec<_> = inherited.into_iter().map(|p| (p, true)).collect();
    if let Some(home) = home {
        for name in [
            ".bitwarden-ssh-agent.sock",
            "Library/Containers/com.bitwarden.desktop/Data/.bitwarden-ssh-agent.sock",
        ] {
            candidates.push((home.join(name), false));
        }
    }
    let mut seen = std::collections::HashSet::new();
    let mut fallback = None;
    for (socket, inherited) in candidates {
        if !seen.insert(socket.clone()) {
            continue;
        }
        match probe_unix(&socket).await {
            Some(0) if inherited && fallback.is_none() => fallback = Some(socket),
            Some(count) if count > 0 => return Some(socket),
            _ => {}
        }
    }
    fallback
}

pub(crate) async fn resolve(
    configured: Option<&str>,
    host: &str,
    port: u16,
    user: &str,
    forwarding: bool,
) -> Option<PathBuf> {
    let opt = configured
        .filter(|s| !s.trim().is_empty())
        .filter(|s| !forwarding || !netcatty_domain::ssh_auth::is_agent_none(Some(s)));
    #[cfg(target_os = "macos")]
    if opt.is_none() {
        let inherited = ["SSH_AUTH_SOCK", "SSH_AUTH_SOCKET"]
            .into_iter()
            .filter_map(std::env::var_os)
            .filter_map(env_agent_socket)
            .collect();
        return discover_darwin(inherited, dirs::home_dir()).await;
    }
    let path = endpoint(opt, host, port, user);
    #[cfg(windows)]
    {
        super::windows_agent::select(path, opt.is_some(), available).await
    }
    #[cfg(unix)]
    {
        let path = path?;
        probe_unix(&path).await?;
        Some(path)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        None
    }
}

pub async fn is_available(
    configured: Option<&str>,
    host: &str,
    port: u16,
    user: &str,
    forwarding: bool,
) -> bool {
    resolve(configured, host, port, user, forwarding)
        .await
        .is_some()
}

#[cfg(test)]
mod tests;
