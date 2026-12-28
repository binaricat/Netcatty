//! An SSH ProxyCommand sends its connection over standard input and output.
use std::io;
use std::process::Stdio;

use bytes::Bytes;
use futures::stream;
use tokio::io::{join, AsyncReadExt};
use tokio::process::Command;
use tokio_util::io::StreamReader;
use tokio_util::task::AbortOnDropHandle;

use crate::{ssh::BoxedStream, TransportError};

fn substitute(template: &str, host: &str, port: u16) -> Result<String, TransportError> {
    fn quote(value: &str) -> Result<String, TransportError> {
        if cfg!(windows) {
            // The template may already quote %h or %p. Substitute only a
            // single host/port token, never cmd syntax or another argument.
            if value.is_empty()
                || !value
                    .chars()
                    .all(|c| c.is_alphanumeric() || ".-_:[]".contains(c))
            {
                return Err(TransportError::Connect(
                    "Invalid Windows proxy target".into(),
                ));
            }
            Ok(value.to_owned())
        } else {
            Ok(format!("'{}'", value.replace('\'', "'\\''")))
        }
    }
    let mut result = String::new();
    let mut chars = template.trim().chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            match chars.peek() {
                Some('%') => {
                    result.push('%');
                    chars.next();
                    continue;
                }
                Some('h') => {
                    result.push_str(&quote(host)?);
                    chars.next();
                    continue;
                }
                Some('p') => {
                    result.push_str(&quote(&port.to_string())?);
                    chars.next();
                    continue;
                }
                _ => {}
            }
        }
        result.push(c);
    }
    if result.is_empty() {
        return Err(TransportError::Connect("Enter a proxy command".into()));
    }
    Ok(result)
}

pub(super) fn open(
    template: &str,
    host: &str,
    port: u16,
    timeout: std::time::Duration,
    ready: impl FnOnce() + Send + 'static,
) -> Result<BoxedStream, TransportError> {
    let command = substitute(template, host, port)?;
    #[cfg(unix)]
    let mut shell = Command::new("/bin/sh");
    #[cfg(unix)]
    shell.arg("-c").arg(command);
    #[cfg(windows)]
    let mut shell = Command::new("cmd.exe");
    #[cfg(windows)]
    {
        shell.args(["/d", "/s", "/c"]);
        // /s strips the outer pair. CRT argument escaping would instead
        // pass backslash-escaped quotes through cmd to the proxy's argv.
        shell.raw_arg(format!("\"{command}\""));
        shell.creation_flags(0x08000000);
    }
    let mut child = shell
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| TransportError::Connect(format!("Starting proxy command: {e}")))?;
    let stdin = child.stdin.take().expect("piped stdin");
    let stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let errors = AbortOnDropHandle::new(tokio::spawn(async move {
        let mut tail = Vec::new();
        let mut buf = [0u8; 1024];
        while let Ok(n) = stderr.read(&mut buf).await {
            if n == 0 {
                break;
            }
            tail.extend_from_slice(&buf[..n]);
            if tail.len() > 4096 {
                tail.drain(..tail.len() - 4096);
            }
        }
        String::from_utf8_lossy(&tail).trim().to_owned()
    }));
    let source = stream::try_unfold(
        (child, stdout, errors, Some(ready)),
        move |(mut child, mut stdout, errors, mut ready)| async move {
            let mut bytes = vec![0u8; 16 * 1024];
            let n = if ready.is_some() {
                tokio::time::timeout(timeout, stdout.read(&mut bytes))
                    .await
                    .map_err(|_| {
                        io::Error::new(
                            io::ErrorKind::TimedOut,
                            "Proxy command did not receive connection data before the TCP timeout",
                        )
                    })??
            } else {
                stdout.read(&mut bytes).await?
            };
            if n == 0 {
                // EOF ends the socket even if the proxy is still waiting for stdin.
                // Give an exiting command a short chance to report its error, sharing
                // the deadline with stderr in case another process inherited that pipe.
                let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(100);
                let Ok(status) = tokio::time::timeout_at(deadline, child.wait()).await else {
                    return Ok(None);
                };
                let status = status?;
                if !status.success() {
                    let tail = tokio::time::timeout_at(deadline, errors)
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .unwrap_or_default();
                    return Err(io::Error::other(format!(
                        "Proxy command exited ({status}): {tail}"
                    )));
                }
                return Ok(None);
            }
            if let Some(ready) = ready.take() {
                ready();
            }
            bytes.truncate(n);
            Ok(Some((Bytes::from(bytes), (child, stdout, errors, ready))))
        },
    );
    Ok(Box::new(join(StreamReader::new(Box::pin(source)), stdin)))
}

#[cfg(all(test, windows))]
#[tokio::test]
async fn windows_proxy_receives_literal_arguments_without_shell_syntax() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("proxy args.js");
    std::fs::write(
        &script,
        "for(var i=0;i<WScript.Arguments.length;i++) WScript.StdOut.Write(WScript.Arguments(i)+'|');",
    )
    .unwrap();
    let template = format!(
        r#"cscript.exe //nologo //E:JScript "{}" %h %p "%h:%p" "user option""#,
        script.display()
    );
    let mut stream = open(
        &template,
        "127.0.0.1",
        18652,
        std::time::Duration::from_secs(5),
        || {},
    )
    .unwrap();
    let mut argv = String::new();
    stream.read_to_string(&mut argv).await.unwrap();
    assert_eq!(argv, "127.0.0.1|18652|127.0.0.1:18652|user option|");
    for host in ["a&b", "a|b", "a b", "a\"b", "%PATH%", "!VAR!", "a\nb"] {
        assert!(substitute(&template, host, 22).is_err());
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    #[tokio::test]
    async fn stdout_eof_ends_the_proxy_even_when_the_command_stays_alive() {
        for banner in ["", "hello"] {
            let ready = Arc::new(AtomicBool::new(false));
            let check = ready.clone();
            let mut proxy = open(
                &format!("printf '{banner}'; exec 1>&-; exec sleep 10"),
                "127.0.0.1",
                22,
                std::time::Duration::from_secs(2),
                move || check.store(true, Ordering::SeqCst),
            )
            .unwrap();
            let mut data = String::new();
            tokio::time::timeout(
                std::time::Duration::from_secs(1),
                proxy.read_to_string(&mut data),
            )
            .await
            .expect("SSH must see EOF before the process exits")
            .unwrap();
            assert_eq!(data, banner);
            assert_eq!(ready.load(Ordering::SeqCst), !banner.is_empty());
        }
    }

    #[tokio::test]
    async fn command_reports_readiness_only_after_data_and_preserves_banner() {
        let ready = Arc::new(AtomicBool::new(false));
        let check = ready.clone();
        let mut stream = open(
            "printf '%%s' %h",
            "name with ' quote",
            22,
            std::time::Duration::from_secs(3),
            move || {
                check.store(true, Ordering::SeqCst);
            },
        )
        .unwrap();
        assert!(!ready.load(Ordering::SeqCst));
        let mut banner = String::new();
        stream.read_to_string(&mut banner).await.unwrap();
        assert_eq!(banner, "name with ' quote");
        assert!(ready.load(Ordering::SeqCst));
        let mut failed = open(
            "echo 'fixture proxy unavailable' >&2; exit 9",
            "local",
            22,
            std::time::Duration::from_secs(3),
            || panic!("no connection data"),
        )
        .unwrap();
        assert!(failed
            .read_to_end(&mut Vec::new())
            .await
            .unwrap_err()
            .to_string()
            .contains("fixture proxy unavailable"));
    }
}
