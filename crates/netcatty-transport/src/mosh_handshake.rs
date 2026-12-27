//! Interactive Mosh SSH handshake helpers (`electron/bridges/terminalBridge/moshSession.cjs`).
//!
//! The sniffer accepts `MOSH CONNECT` with or without a trailing newline and
//! ignores terminal control sequences. The responder may answer one saved
//! password or key passphrase. It never answers MFA, OTP, or host-key prompts.

use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandshakePrompt {
    None,
    Password,
    Passphrase,
    HostKey,
    Mfa,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandshakeReply {
    Silent,
    Answered(String),
    NeedsUser(HandshakePrompt),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoshGrant {
    pub port: u16,
    pub key: String,
    pub host: Option<String>,
}

pub struct MoshConnectSniffer {
    pending: String,
    grant: Option<MoshGrant>,
}

impl Default for MoshConnectSniffer {
    fn default() -> Self {
        Self::new()
    }
}

impl MoshConnectSniffer {
    pub fn new() -> Self {
        Self {
            pending: String::new(),
            grant: None,
        }
    }

    pub fn grant(&self) -> Option<&MoshGrant> {
        self.grant.as_ref()
    }

    pub fn feed(&mut self, chunk: &str) -> Option<MoshGrant> {
        if self.grant.is_some() || chunk.is_empty() {
            return self.grant.clone();
        }
        self.pending.push_str(chunk);
        if self.pending.len() > 8192 {
            let start = self.pending.len() - 4096;
            self.pending.drain(..start);
        }
        self.grant = parse_grant_text(&self.pending);
        self.grant.clone()
    }
}

pub fn parse_grant_text(output: &str) -> Option<MoshGrant> {
    let cleaned = strip_controls(output);
    let mut host = None;
    let mut grant = None;
    for line in cleaned.split(['\n', '\r']) {
        let mut words = line.split_whitespace();
        if words.next() != Some("MOSH") {
            continue;
        }
        match words.next() {
            Some("IP") => host = words.next().map(str::to_owned).or(host),
            Some("CONNECT") => {
                if let Some(parsed) = parse_connect_words(words) {
                    grant = Some(parsed);
                }
            }
            _ => {}
        }
    }
    if grant.is_none() {
        if let Some(index) = cleaned.rfind("MOSH CONNECT") {
            let mut words = cleaned[index..].split_whitespace();
            let _ = words.next();
            let _ = words.next();
            grant = parse_connect_words(words);
        }
    }
    grant.map(|mut grant| {
        grant.host = host;
        grant
    })
}

fn parse_connect_words<'a>(mut words: impl Iterator<Item = &'a str>) -> Option<MoshGrant> {
    let port = words.next()?.parse::<u16>().ok().filter(|port| *port != 0)?;
    let key = words.next()?.trim_end_matches('=');
    if words.next().is_some() || !valid_key(key) {
        return None;
    }
    Some(MoshGrant {
        port,
        key: key.to_owned(),
        host: None,
    })
}

fn valid_key(key: &str) -> bool {
    key.len() == 22 && STANDARD_NO_PAD.decode(key).is_ok_and(|bytes| bytes.len() == 16)
}

fn strip_controls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            match chars.peek() {
                Some('[') => {
                    chars.next();
                    for next in chars.by_ref() {
                        if ('@'..='~').contains(&next) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    for next in chars.by_ref() {
                        if next == '\u{7}' || next == '\\' {
                            break;
                        }
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
            continue;
        }
        if ch.is_control() && ch != '\n' && ch != '\r' && ch != '\t' {
            continue;
        }
        out.push(ch);
    }
    out
}

pub fn classify_prompt(text: &str) -> HandshakePrompt {
    let tail = strip_controls(text);
    let tail = tail
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    let lower = tail.to_ascii_lowercase();
    if lower.contains("verification code")
        || lower.contains("one-time password")
        || lower.contains("one time password")
        || lower.contains("one-time code")
        || lower.contains("authentication code")
        || lower.contains("duo passcode")
        || lower.ends_with("otp:")
        || lower.ends_with("passcode:")
        || lower.ends_with("token:")
    {
        return HandshakePrompt::Mfa;
    }
    if lower.contains("passphrase") && lower.trim_end().ends_with(':') {
        return HandshakePrompt::Passphrase;
    }
    if lower.contains("password") && lower.trim_end().ends_with(':') {
        return HandshakePrompt::Password;
    }
    if lower.contains("are you sure you want to continue connecting") {
        return HandshakePrompt::HostKey;
    }
    HandshakePrompt::None
}

#[derive(Debug, Default)]
pub struct HandshakeResponder {
    tail: String,
    answered_password: bool,
    answered_passphrase: bool,
}

impl HandshakeResponder {
    pub fn push(&mut self, chunk: &str, password: Option<&str>, passphrase: Option<&str>) -> HandshakeReply {
        if chunk.is_empty() {
            return HandshakeReply::Silent;
        }
        self.tail.push_str(chunk);
        if self.tail.len() > 512 {
            let start = self.tail.len() - 512;
            self.tail.drain(..start);
        }
        match classify_prompt(&self.tail) {
            HandshakePrompt::Passphrase
                if !self.answered_passphrase && passphrase.is_some_and(|value| !value.is_empty()) =>
            {
                self.answered_passphrase = true;
                HandshakeReply::Answered(format!("{}\r", passphrase.unwrap_or_default()))
            }
            HandshakePrompt::Password
                if !self.answered_password && password.is_some_and(|value| !value.is_empty()) =>
            {
                self.answered_password = true;
                HandshakeReply::Answered(format!("{}\r", password.unwrap_or_default()))
            }
            HandshakePrompt::None => HandshakeReply::Silent,
            prompt => HandshakeReply::NeedsUser(prompt),
        }
    }
}

/// SSH handshake PTY that is replaced by `mosh-client` after `MOSH CONNECT`.
///
/// The session id stays the same. Later writes belong to the client process.
/// `MOSH IP` and `MOSH CONNECT` are removed from the text shown in the terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoshClientPlan {
    pub session_id: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

pub struct MoshPtySwap {
    session_id: String,
    phase: &'static str,
    sniffer: MoshConnectSniffer,
    raw: String,
    shown: usize,
    plan: Option<MoshClientPlan>,
}

impl MoshPtySwap {
    pub fn new(session_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            phase: "ssh-pty",
            sniffer: MoshConnectSniffer::new(),
            raw: String::new(),
            shown: 0,
            plan: None,
        }
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn phase(&self) -> &'static str {
        self.phase
    }

    pub fn plan(&self) -> Option<&MoshClientPlan> {
        self.plan.as_ref()
    }

    /// Feed one SSH PTY chunk. Returns the text that may be shown.
    pub fn feed(&mut self, chunk: &str) -> String {
        if self.phase == "mosh-client" {
            return chunk.to_owned();
        }
        let before = self.sniffer.grant().cloned();
        let _ = self.sniffer.feed(chunk);
        self.raw.push_str(chunk);
        let redacted = redact_mosh_secrets(&self.raw);
        let visible = if redacted.len() >= self.shown {
            redacted[self.shown..].to_owned()
        } else {
            String::new()
        };
        self.shown = redacted.len();
        if before.is_none() {
            if let Some(grant) = self.sniffer.grant().cloned() {
                self.phase = "mosh-client";
                self.plan = Some(client_plan(&self.session_id, &grant, None, &[]));
            }
        }
        visible
    }

    pub fn finish(&mut self, client_path: &str, fallback_host: Option<&str>, base_env: &[(String, String)]) -> Option<MoshClientPlan> {
        let grant = self.sniffer.grant()?.clone();
        let mut plan = client_plan(&self.session_id, &grant, fallback_host, base_env);
        plan.command = client_path.to_owned();
        self.phase = "mosh-client";
        self.plan = Some(plan.clone());
        Some(plan)
    }
}

pub fn build_mosh_client_command(client_path: &str, host: &str, port: u16) -> Result<(String, Vec<String>), &'static str> {
    if client_path.is_empty() {
        return Err("mosh-client path is required");
    }
    if host.is_empty() {
        return Err("host is required");
    }
    if port == 0 {
        return Err("port must be > 0");
    }
    Ok((client_path.to_owned(), vec![host.to_owned(), port.to_string()]))
}

fn client_plan(session_id: &str, grant: &MoshGrant, fallback_host: Option<&str>, base_env: &[(String, String)]) -> MoshClientPlan {
    let host = grant.host.clone().unwrap_or_else(|| fallback_host.unwrap_or("").to_owned());
    let (command, args) = build_mosh_client_command("mosh-client", &host, grant.port).unwrap_or_else(|_| {
        ("mosh-client".into(), vec![host.clone(), grant.port.to_string()])
    });
    let mut env: Vec<(String, String)> = base_env.to_vec();
    env.retain(|(key, _)| key != "MOSH_KEY" && key != "MOSH_FALLBACK_HOST" && key != "MOSH_NO_TERM_INIT");
    env.push(("MOSH_KEY".into(), grant.key.clone()));
    env.push(("MOSH_NO_TERM_INIT".into(), "1".into()));
    if !env.iter().any(|(key, _)| key == "TERM") {
        env.push(("TERM".into(), "xterm-256color".into()));
    }
    if let Some(fallback) = fallback_host {
        if grant.host.as_deref().is_some_and(|host| host != fallback) {
            env.push(("MOSH_FALLBACK_HOST".into(), fallback.to_owned()));
        }
    }
    MoshClientPlan {
        session_id: session_id.to_owned(),
        command,
        args,
        env,
    }
}

fn redact_mosh_secrets(text: &str) -> String {
    let cleaned = strip_controls(text);
    let mut out = String::new();
    let mut rest = cleaned.as_str();
    while !rest.is_empty() {
        if let Some(index) = rest.find('\n') {
            let line = &rest[..index];
            if !secret_mosh_line(line) {
                out.push_str(line);
                out.push('\n');
            }
            rest = &rest[index + 1..];
        } else if secret_mosh_line(rest) || secret_mosh_prefix(rest) {
            break;
        } else {
            out.push_str(rest);
            break;
        }
    }
    out
}

fn secret_mosh_line(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("MOSH CONNECT") || line.starts_with("MOSH IP")
}

fn secret_mosh_prefix(tail: &str) -> bool {
    let tail = tail.trim_start();
    !tail.is_empty() && ("MOSH CONNECT".starts_with(tail) || "MOSH IP".starts_with(tail))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_lines_survive_controls_missing_newlines_and_private_addresses() {
        let mut sniffer = MoshConnectSniffer::new();
        assert!(sniffer.feed("banner\r\nMOSH IP 10.1.2.3\r\nMOSH CON").is_none());
        let grant = sniffer
            .feed("NECT 60001 AAAAAAAAAAAAAAAAAAAAAA\u{1b}[?25h")
            .expect("unterminated grant");
        assert_eq!(grant.port, 60001);
        assert_eq!(grant.key, "AAAAAAAAAAAAAAAAAAAAAA");
        assert_eq!(grant.host.as_deref(), Some("10.1.2.3"));
    }

    #[test]
    fn saved_secrets_answer_once_and_mfa_or_host_keys_stay_interactive() {
        let mut responder = HandshakeResponder::default();
        assert_eq!(
            responder.push("user@host's password: ", Some("secret"), None),
            HandshakeReply::Answered("secret\r".into())
        );
        assert_eq!(
            responder.push("password: ", Some("secret"), None),
            HandshakeReply::NeedsUser(HandshakePrompt::Password)
        );
        let mut mfa = HandshakeResponder::default();
        assert_eq!(
            mfa.push("Verification code:", Some("secret"), Some("phrase")),
            HandshakeReply::NeedsUser(HandshakePrompt::Mfa)
        );
        let mut host = HandshakeResponder::default();
        assert_eq!(
            host.push("Are you sure you want to continue connecting (yes/no/[fingerprint])?", Some("secret"), None),
            HandshakeReply::NeedsUser(HandshakePrompt::HostKey)
        );
        let mut phrase = HandshakeResponder::default();
        assert_eq!(
            phrase.push("Enter passphrase for key: ", None, Some("phrase")),
            HandshakeReply::Answered("phrase\r".into())
        );
    }

    #[test]
    fn ssh_pty_swaps_to_mosh_client_without_changing_the_session_id() {
        let mut swap = MoshPtySwap::new("session-9");
        assert_eq!(swap.phase(), "ssh-pty");
        let shown = swap.feed("banner\nMOSH IP 10.1.2.3\nMOSH CON");
        assert!(!shown.contains("10.1.2.3"));
        assert_eq!(swap.phase(), "ssh-pty");
        let shown = swap.feed("NECT 60001 AAAAAAAAAAAAAAAAAAAAAA");
        assert!(!shown.contains("AAAAAAAAAAAAAAAAAAAAAA"));
        assert_eq!(swap.phase(), "mosh-client");
        assert_eq!(swap.session_id(), "session-9");
        let plan = swap
            .finish(" /opt/mosh-client ", Some("bastion.example"), &[("LANG".into(), "C.UTF-8".into())])
            .unwrap();
        assert_eq!(plan.session_id, "session-9");
        assert_eq!(plan.command, " /opt/mosh-client ");
        assert_eq!(plan.args, vec!["10.1.2.3".to_string(), "60001".to_string()]);
        assert!(plan.env.iter().any(|(key, value)| key == "MOSH_KEY" && value == "AAAAAAAAAAAAAAAAAAAAAA"));
        assert!(plan.env.iter().any(|(key, value)| key == "MOSH_NO_TERM_INIT" && value == "1"));
        assert!(plan.env.iter().any(|(key, value)| key == "MOSH_FALLBACK_HOST" && value == "bastion.example"));
        assert!(build_mosh_client_command("", "host", 1).is_err());
        assert!(build_mosh_client_command("mosh-client", "", 1).is_err());
        assert!(build_mosh_client_command("mosh-client", "host", 0).is_err());
        let mut waiting = MoshPtySwap::new("session-9");
        waiting.feed("Verification code:");
        assert!(waiting.finish("mosh-client", None, &[]).is_none());
        assert_eq!(waiting.phase(), "ssh-pty");
    }
}
