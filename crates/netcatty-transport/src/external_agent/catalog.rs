//! Read-only catalog requests. Never send prompts, create chat sessions or
//! return arbitrary CLI output to the UI.
use super::{process::Process, ExternalAgentKind};
use serde_json::{json, Value};
use std::{path::Path, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

const LIMIT: u64 = 1024 * 1024;

pub async fn probe_agent_models(
    kind: ExternalAgentKind, command: &str, cwd: &Path, claude: &super::ClaudeOptions,
) -> Option<Vec<String>> {
    use ExternalAgentKind::*;
    let args: &[&str] = match kind {
        CodexSdk | CodexAppServer => return super::probe_codex_models(command, cwd).await,
        Grok | GrokStreaming => &["--no-auto-update", "models"],
        OpenCode | Mimo | Agy | Cursor => &["models"],
        CodeBuddy => &["--help"],
        ClaudeCode => &["--print", "--input-format", "stream-json", "--output-format", "stream-json",
            "--verbose", "--no-session-persistence", "--strict-mcp-config", "--tools", ""],
        Copilot => &["--headless", "--no-auto-update", "--stdio"],
        Acp => return None,
    };
    let mut child = if kind == ClaudeCode {
        let mut args = args.iter().map(|arg| (*arg).to_owned()).collect();
        super::claude::spawn_configured(command, &mut args, cwd, claude)
    } else {
        Process::spawn(command, args, cwd)
    }.ok()?;
    let output = child.0.stdout.take()?.take(LIMIT + 1);
    let mut input = child.0.stdin.take()?;
    let request = async {
        if kind == ClaudeCode {
            let init = json!({"type":"control_request","request_id":"netcatty-models",
                "request":{"subtype":"initialize"}});
            input.write_all(format!("{init}\n").as_bytes()).await.ok()?;
            let mut lines = BufReader::new(output).lines();
            while let Some(line) = lines.next_line().await.ok()? {
                let msg: Value = serde_json::from_str(&line).ok()?;
                if msg["type"] == "control_response" && msg["response"]["request_id"] == "netcatty-models" {
                    return ids(&msg["response"]["response"]["models"]);
                }
            }
            return None;
        }
        if kind == Copilot {
            let msg = json!({"jsonrpc":"2.0","method":"models.list","id":1,"params":{}}).to_string();
            input.write_all(format!("Content-Length: {}\r\n\r\n{msg}", msg.len()).as_bytes()).await.ok()?;
            let mut reader = BufReader::new(output);
            loop {
                let mut len = None;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).await.ok()? == 0 { return None; }
                    if line.trim().is_empty() { break; }
                    if let Some(n) = line.strip_prefix("Content-Length:") {
                        len = Some(n.trim().parse::<usize>().ok()?);
                    }
                }
                let mut frame = vec![0; len.filter(|n| *n <= LIMIT as usize)?];
                reader.read_exact(&mut frame).await.ok()?;
                let msg: Value = serde_json::from_slice(&frame).ok()?;
                if msg["id"] == 1 { return ids(&msg["result"]["models"]); }
            }
        }
        drop(input);
        let mut text = String::new();
        let mut output = output;
        output.read_to_string(&mut text).await.ok()?;
        if text.len() > LIMIT as usize || !child.0.wait().await.ok()?.success() {
            return None;
        }
        Some(parse(kind, &text))
    };
    let seconds = if matches!(kind, OpenCode | Mimo) {30} else {10};
    let result = tokio::time::timeout(Duration::from_secs(seconds), request).await.ok().flatten();
    child.stop(false).await;
    result.filter(|rows| !rows.is_empty())
}

fn ids(rows: &Value) -> Option<Vec<String>> {
    rows.as_array()?.iter().map(|m| {
        m["value"].as_str().or_else(|| m["id"].as_str()).or_else(|| m.as_str()).map(str::to_owned)
    }).collect()
}

fn parse(kind: ExternalAgentKind, text: &str) -> Vec<String> {
    use ExternalAgentKind::*;
    let mut models = Vec::new();
    let mut add = |id: &str| {
        let id = id.trim();
        if id.starts_with(|c: char| c.is_ascii_alphanumeric()) && id.len() <= 256
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-/:".contains(&b))
            && !models.iter().any(|m| m == id) {
            models.push(id.to_owned());
        }
    };
    for line in text.lines().map(str::trim) {
        match kind {
            Grok | GrokStreaming => {
                if let Some(id) = line.strip_prefix("Default model:") { add(id); }
                if line.starts_with(['*', '-', '•', '‣']) {
                    if let Some(id) = line.trim_start_matches(['*','-','•','‣']).split_whitespace().next() {
                        if id.starts_with("grok-") { add(id); }
                    }
                }
            }
            OpenCode | Mimo if line.split_once('/').is_some_and(|(p,m)| !p.is_empty() && !m.is_empty()) => add(line),
            CodeBuddy if line.contains("--model ") => {
                if let Some((_, list)) = line.split_once("Currently supported: (") {
                    if let Some((items, _)) = list.split_once(')') {
                        items.split(',').for_each(&mut add);
                    }
                }
            }
            Agy => {
                let id = line.split('\t').next().unwrap_or("");
                if id.contains('-') || line.contains('\t') { add(id); }
            }
            Cursor => {
                if let Some((id, _)) = line.split_once(" - ") { add(id); }
            }
            _ => {}
        }
    }
    models
}

#[cfg(test)]
mod tests;
