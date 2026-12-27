//! Only the explicit setup action may fall back to the foreground shell.
//! Keep the payload in that shell's memory, never in a shared temporary file.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use sha2::{Digest, Sha256};

const TIMEOUT:&str="Foreground directory tracking setup failed or did not finish. Check the terminal; manual OSC 7 configuration is also available.";

fn marker(prefix: &str, value: &str) -> String {
    format!(r#"printf '\n%s%s\n' '{prefix}' '{value}'"#)
}

fn answer<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let (complete, _) = text.rsplit_once('\n')?;
    complete
        .lines()
        .find_map(|line| line.trim_end_matches('\r').strip_prefix(prefix))
}

fn probe(prefix: &str, fish: bool) -> String {
    let unknown = marker(prefix, "unknown");
    if fish {
        let yes = marker(prefix, "fish");
        return format!(" if status is-interactive; {yes}; else; {unknown}; end\r");
    }
    let bash = marker(prefix, "bash");
    let zsh = marker(prefix, "zsh");
    format!(
        r#" case "$-" in *i*) if test -n "${{ZSH_VERSION-}}"; then {zsh}; elif test -n "${{BASH_VERSION-}}"; then {bash}; else {unknown}; fi;; *) {unknown};; esac; {}"#,
        result::BASH_CLEANUP
    ) + "\r"
}

// No executable input from the remote system. The fixed runner verifies the
// same bytes it passes to sh, including the installer's terminating newline.
fn runner() -> String {
    let digest = format!("{:x}", Sha256::digest(format!("{INSTALL}\n").as_bytes()));
    let script = r#"c=$(base64 -d) || exit 1; h=$(printf "%s\n" "$c" | sha256sum 2>/dev/null | cut -d" " -f1); [ -n "$h" ] || h=$(printf "%s\n" "$c" | shasum -a 256 2>/dev/null | cut -d" " -f1); [ -n "$h" ] || h=$(printf "%s\n" "$c" | openssl dgst -sha256 2>/dev/null | sed "s/^.* //"); [ "$h" = "@DIGEST@" ] || exit 1; printf "%s\n" "$c" | sh"#;
    script.replace("@DIGEST@", &digest)
}

fn commands(shell: &str, nonce: &str) -> Vec<(String, String)> {
    let mut lines = Vec::new();
    let var = format!("__netcatty_osc7_{nonce}");
    let cleanup = if shell == "bash" {
        format!("; {}", result::BASH_CLEANUP)
    } else {
        String::new()
    };
    let data = STANDARD.encode(INSTALL);
    for (i, chunk) in data.as_bytes().chunks(1800).enumerate() {
        let prefix = format!("__NETCATTY_OSC7_{nonce}_{i}__=");
        let chunk = std::str::from_utf8(chunk).unwrap();
        let previous = if i == 0 {
            String::new()
        } else {
            format!("\"${var}\"")
        };
        let set = if shell == "fish" {
            format!("set -g {var} {previous}'{chunk}'")
        } else {
            format!("{var}={previous}'{chunk}'")
        };
        let ack = marker(&prefix, "ok");
        lines.push((format!(" {set} && {ack}{cleanup}\r"), prefix));
    }
    let prefix = format!("__NETCATTY_OSC7_{nonce}_DONE__=");
    let ok = marker(&prefix, "ok");
    let failed = marker(&prefix, "failed");
    let (extra, reload) = match shell {
        "bash" => (
            "",
            r#". "$HOME/.bashrc" >/dev/null 2>&1 && osc7_cwd 2>/dev/null"#,
        ),
        "zsh" => (
            r#"NETCATTY_ZDOTDIR="${ZDOTDIR:-}""#,
            r#". "${ZDOTDIR:-$HOME}/.zshrc" >/dev/null 2>&1 && osc7_cwd 2>/dev/null"#,
        ),
        "fish" => (
            r#"NETCATTY_XDG_CONFIG_HOME="$XDG_CONFIG_HOME""#,
            r#"source (test -n "$XDG_CONFIG_HOME"; and echo "$XDG_CONFIG_HOME"; or echo "$HOME/.config")/fish/config.fish >/dev/null 2>&1 && __netcatty_osc7_cwd 2>/dev/null"#,
        ),
        _ => return Vec::new(),
    };
    let run = format!(
        "printf '%s' \"${var}\" | env NETCATTY_OSC7_FORCE_SHELL={shell} {extra} sh -c '{}'",
        runner()
    );
    let last = if shell == "fish" {
        format!(" if {run} && {reload}; {ok}; else; {failed}; end; set -e {var}\r")
    } else {
        format!(" if {run} && {reload}; then {ok}; else {failed}; fi; unset {var}{cleanup}\r")
    };
    lines.push((last, prefix));
    lines
}

impl Action {
    async fn send_and_wait(
        &self,
        line: String,
        prefix: &str,
        seconds: u32,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        // A unique prefix per write and a complete line distinguish this ACK
        // from command echo, past attempts and partial frames. Leave the
        // script runner's shared read cursor untouched.
        if self.output.is_closed() || self.output.read_tail(65536).contains(prefix) {
            return Err(LOST.into());
        }
        self.write(line, "", cx).await?;
        for _ in 0..seconds * 40 {
            self.with_session(cx, |_, _| ())?;
            if self.output.is_closed() {
                return Err(LOST.into());
            }
            if let Some(value) = answer(&self.output.read_tail(65536), prefix) {
                return Ok(value.to_owned());
            }
            cx.background_executor()
                .timer(Duration::from_millis(25))
                .await;
        }
        Err(TIMEOUT.into())
    }

    pub(super) async fn foreground(
        &self,
        expected: Option<&str>,
        cx: &mut AsyncApp,
    ) -> Result<Outcome, String> {
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        let prefix = format!("__NETCATTY_OSC7_{nonce}_SHELL__=");
        let shell = self
            .send_and_wait(probe(&prefix, expected == Some("fish")), &prefix, 5, cx)
            .await?;
        if !matches!(shell.as_str(), "bash" | "zsh")
            && !(shell == "fish" && expected == Some("fish"))
            || expected.is_some_and(|s| s != shell)
        {
            return Err(IDLE.into());
        }
        let lines = commands(&shell, &nonce);
        let count = lines.len();
        for (i, (line, prefix)) in lines.into_iter().enumerate() {
            for _ in 0..200 {
                if self.with_session(cx, |e, cx| idle(e.read(cx)))? {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;
            }
            let seconds = if i + 1 == count { 20 } else { 5 };
            if self.send_and_wait(line, &prefix, seconds, cx).await? != "ok" {
                return Err(TIMEOUT.into());
            }
        }
        Ok(Outcome::Sent)
    }
}

#[cfg(test)]
mod tests;
