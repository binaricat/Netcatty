//! Built-in SSH supports Windows OpenSSH, Pageant and local Cygwin/MSYS sockets.
use std::io;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const OPENSSH_PIPE: &str = r"\\.\pipe\openssh-ssh-agent";
/// Win32 `ERROR_PIPE_BUSY`: another client is connecting and the next instance is not ready.
const ERROR_PIPE_BUSY: i32 = 231;
/// Stay inside `agent_socket::available`'s 1500ms probe timeout.
const PIPE_BUSY_RETRY_DEADLINE: std::time::Duration = std::time::Duration::from_millis(1100);
const PIPE_BUSY_RETRY_INITIAL_DELAY: std::time::Duration = std::time::Duration::from_millis(10);
const PIPE_BUSY_RETRY_MAX_DELAY: std::time::Duration = std::time::Duration::from_millis(50);

fn is_pipe_busy(err: &io::Error) -> bool {
    err.raw_os_error() == Some(ERROR_PIPE_BUSY)
}

/// Retry a Windows named-pipe open while the server reports `ERROR_PIPE_BUSY`.
async fn retry_named_pipe_open<T>(mut open: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let deadline = std::time::Instant::now() + PIPE_BUSY_RETRY_DEADLINE;
    let mut delay = PIPE_BUSY_RETRY_INITIAL_DELAY;
    loop {
        match open() {
            Ok(value) => return Ok(value),
            Err(err) if is_pipe_busy(&err) => {
                let now = std::time::Instant::now();
                if now >= deadline {
                    return Err(err);
                }
                let remaining = deadline.saturating_duration_since(now);
                tokio::time::sleep(delay.min(remaining)).await;
                delay = delay.saturating_mul(2).min(PIPE_BUSY_RETRY_MAX_DELAY);
            }
            Err(err) => return Err(err),
        }
    }
}

fn normalize(path: PathBuf) -> Option<PathBuf> {
    let value = path.to_str()?.trim().trim_matches(['"', '\'']).trim();
    if value.is_empty() || value.eq_ignore_ascii_case("none") || value.contains(['\r', '\n', '\0'])
    {
        return None;
    }
    let pipe = value.replace('/', r"\");
    if netcatty_domain::protocol::is_windows_named_pipe_path(&pipe) {
        return Some(format!(r"\\.\pipe\{}", &pipe[r"\\.\pipe\".len()..]).into());
    }
    // A Cygwin descriptor must be local, even when supplied via SSH_AUTH_SOCK.
    if pipe.starts_with(r"\\") {
        return None;
    }
    Some(
        if value.eq_ignore_ascii_case("pageant") {
            "pageant"
        } else {
            value
        }
        .into(),
    )
}

/// Only automatic selection may fall back from an inherited socket to OpenSSH.
/// In particular, an explicit but unresolved environment reference stays disabled.
pub(super) async fn select(
    path: Option<PathBuf>,
    explicit: bool,
    mut probe: impl AsyncFnMut(&Path) -> bool,
) -> Option<PathBuf> {
    if let Some(candidate) = path.and_then(normalize) {
        if probe(&candidate).await {
            return Some(candidate);
        }
        if candidate.as_os_str().eq_ignore_ascii_case(OPENSSH_PIPE) {
            return None;
        }
    }
    if explicit {
        return None;
    }
    let default = PathBuf::from(OPENSSH_PIPE);
    probe(&default).await.then_some(default)
}

#[cfg(windows)]
pub(super) async fn connect(
    path: &std::path::Path,
) -> io::Result<Box<dyn russh::keys::agent::client::AgentStream + Send + Unpin>> {
    use russh::keys::agent::client::AgentClient;
    let target = path.to_string_lossy();
    if target.eq_ignore_ascii_case("pageant") {
        return AgentClient::connect_pageant()
            .await
            .map(|c| c.into_inner())
            .map_err(|e| io::Error::other(e.to_string()));
    }
    if netcatty_domain::protocol::is_windows_named_pipe_path(&target) {
        let pipe = retry_named_pipe_open(|| {
            tokio::net::windows::named_pipe::ClientOptions::new().open(path)
        })
        .await?;
        return Ok(Box::new(pipe));
    }
    let stream = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        let descriptor = match read_descriptor(path).await {
            Ok(bytes) => bytes,
            Err(_) => {
                let output = tokio::process::Command::new("cygpath")
                    .args(["-w", "--"])
                    .arg(path)
                    .kill_on_drop(true)
                    .creation_flags(0x08000000)
                    .output()
                    .await?;
                if !output.status.success() {
                    return Err(invalid());
                }
                let converted = String::from_utf8(output.stdout).map_err(|_| invalid())?;
                read_descriptor(std::path::Path::new(converted.trim())).await?
            }
        };
        cygwin(&descriptor).await
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "SSH agent did not respond"))??;
    Ok(Box::new(stream))
}

#[cfg(windows)]
async fn read_descriptor(path: &std::path::Path) -> io::Result<Vec<u8>> {
    if path.to_string_lossy().starts_with(r"\\") || !tokio::fs::metadata(path).await?.is_file() {
        return Err(invalid());
    }
    let mut descriptor = Vec::new();
    tokio::fs::File::open(path)
        .await?
        .take(128)
        .read_to_end(&mut descriptor)
        .await?;
    Ok(descriptor)
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Invalid local Cygwin SSH agent socket",
    )
}

fn parse_descriptor(bytes: &[u8]) -> io::Result<(u16, [u8; 16])> {
    let socket = bytes.strip_prefix(b"!<socket >").ok_or_else(invalid)?;
    let n = socket.iter().position(|&c| c == b' ').ok_or_else(invalid)?;
    let port = std::str::from_utf8(&socket[..n])
        .ok()
        .and_then(|p| p.parse::<u16>().ok())
        .filter(|p| *p != 0)
        .ok_or_else(invalid)?;
    let data = socket[n..]
        .strip_prefix(b" s ")
        .and_then(|b| b.get(..35))
        .ok_or_else(invalid)?;
    let mut token = [0; 16];
    let mut words = data.split(|&b| b == b'-');
    for chunk in token.chunks_exact_mut(4) {
        let word = words
            .next()
            .filter(|v| v.len() == 8 && v.iter().all(u8::is_ascii_hexdigit))
            .ok_or_else(invalid)?;
        let value = u32::from_str_radix(std::str::from_utf8(word).map_err(|_| invalid())?, 16)
            .map_err(|_| invalid())?;
        chunk.copy_from_slice(&value.to_le_bytes());
    }
    Ok((port, token))
}

async fn cygwin(bytes: &[u8]) -> io::Result<TcpStream> {
    let (port, token) = parse_descriptor(bytes)?;
    let mut credentials = [0; 12];
    for retry in [false, true] {
        let mut stream = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).await?;
        stream.write_all(&token).await?;
        let mut echo = [0; 16];
        stream.read_exact(&mut echo).await?;
        if echo != token {
            return Err(invalid());
        }
        stream.write_all(&credentials).await?;
        stream.read_exact(&mut credentials).await?;
        if retry {
            return Ok(stream);
        }
        credentials[..4].copy_from_slice(&std::process::id().to_le_bytes());
    }
    Err(invalid())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn windows_auto_selection_prefers_inherited_then_falls_back_only_once() {
        for (path, explicit, attempts, result) in [
            (
                Some(r#" "//./PIPE/custom/key" "#),
                false,
                vec![r"\\.\pipe\custom\key"],
                Some(r"\\.\pipe\custom\key"),
            ),
            (
                Some("//./pipe/stale"),
                false,
                vec![r"\\.\pipe\stale", OPENSSH_PIPE],
                Some(OPENSSH_PIPE),
            ),
            (Some("//./pipe/stale"), true, vec![r"\\.\pipe\stale"], None),
            (
                Some("//./PIPE/OPENSSH-SSH-AGENT"),
                false,
                vec![r"\\.\pipe\OPENSSH-SSH-AGENT"],
                None,
            ),
            (Some("NONE"), true, vec![], None),
            (None, true, vec![], None),
            (None, false, vec![OPENSSH_PIPE], Some(OPENSSH_PIPE)),
            (Some("Pageant"), true, vec!["pageant"], Some("pageant")),
            (
                Some("/tmp/agent"),
                true,
                vec!["/tmp/agent"],
                Some("/tmp/agent"),
            ),
            (Some("//remote/pipe/socket"), true, vec![], None),
        ] {
            let mut seen = Vec::new();
            let selected = select(path.map(PathBuf::from), explicit, async |candidate| {
                seen.push(candidate.to_str().unwrap().to_owned());
                Some(candidate) == result.map(Path::new)
            })
            .await;
            assert_eq!(selected.as_deref(), result.map(Path::new));
            assert_eq!(seen, attempts);
        }
    }

    fn pipe_busy() -> io::Error {
        io::Error::from_raw_os_error(ERROR_PIPE_BUSY)
    }

    #[tokio::test]
    async fn named_pipe_open_succeeds_after_transient_error_pipe_busy() {
        let attempts = std::cell::Cell::new(0);
        let opened = retry_named_pipe_open(|| {
            let next = attempts.get() + 1;
            attempts.set(next);
            if next < 3 {
                Err(pipe_busy())
            } else {
                Ok("opened")
            }
        })
        .await
        .unwrap();
        assert_eq!(opened, "opened");
        assert_eq!(attempts.get(), 3);
    }

    #[tokio::test]
    async fn named_pipe_open_fails_immediately_on_non_busy_errors() {
        for make_error in [
            || io::Error::from(io::ErrorKind::NotFound),
            || io::Error::from(io::ErrorKind::PermissionDenied),
            || io::Error::from_raw_os_error(2),
        ] {
            let attempts = std::cell::Cell::new(0);
            let expected = make_error();
            let err = retry_named_pipe_open(|| {
                attempts.set(attempts.get() + 1);
                Err::<(), _>(make_error())
            })
            .await
            .unwrap_err();
            assert_eq!(attempts.get(), 1);
            assert_eq!(err.kind(), expected.kind());
            assert_eq!(err.raw_os_error(), expected.raw_os_error());
        }
    }

    #[tokio::test]
    async fn named_pipe_open_returns_error_pipe_busy_when_retry_budget_is_exhausted() {
        let attempts = std::cell::Cell::new(0);
        let started = std::time::Instant::now();
        let err = retry_named_pipe_open(|| {
            attempts.set(attempts.get() + 1);
            Err::<(), _>(pipe_busy())
        })
        .await
        .unwrap_err();
        let elapsed = started.elapsed();
        assert_eq!(err.raw_os_error(), Some(ERROR_PIPE_BUSY));
        assert!(
            attempts.get() > 1,
            "expected retries while the pipe stayed busy, got {} attempt(s)",
            attempts.get()
        );
        assert!(
            elapsed < std::time::Duration::from_millis(1500),
            "retry wait must stay inside the 1500ms agent probe timeout, elapsed {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn cygwin_agent_preserves_first_frame_after_negotiation() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let descriptor = format!("!<socket >{port} s 01020304-01020304-01020304-01020304");
        let server = tokio::spawn(async move {
            for retry in [false, true] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut token = [0; 16];
                stream.read_exact(&mut token).await.unwrap();
                assert_eq!(token, [4, 3, 2, 1].repeat(4).as_slice());
                stream.write_all(&token).await.unwrap();
                let mut credentials = [0; 12];
                stream.read_exact(&mut credentials).await.unwrap();
                if retry {
                    assert_eq!(&credentials[..4], &std::process::id().to_le_bytes());
                    assert_eq!(&credentials[4..], &[1; 8]);
                } else {
                    assert_eq!(credentials, [0; 12]);
                }
                stream.write_all(&[1; 12]).await.unwrap();
                if retry {
                    stream.write_all(b"A").await.unwrap();
                }
            }
        });
        let mut stream = cygwin(descriptor.as_bytes()).await.unwrap();
        assert_eq!(stream.read_u8().await.unwrap(), b'A');
        server.await.unwrap();
    }
}
