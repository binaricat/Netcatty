//! OpenCode 1.x only, when native questions are explicitly enabled. A new
//! authenticated loopback sidecar is owned and reaped by each turn.
use super::{process::Process, ExternalAgentTurn};
use crate::types::{AiPermissionMode, AiStreamChunk};
use async_channel::Sender;
use reqwest::{Method, Response};
use serde_json::{json, Value};
use std::{path::Path, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

mod api;
mod events;
mod questions;
use api::Api;

#[cfg(all(test, unix))]
mod tests;

const CANCELLED: &str = "external agent cancelled";
const INVALID: &str = "Invalid OpenCode response";
const HTTP_ERROR: &str = "OpenCode local request failed";
const LIMIT: usize = 32 * 1024 * 1024;

pub struct OpenCodeRequest<'a> {
    pub command: &'a str,
    pub cwd: &'a Path,
    pub prompt: &'a str,
    pub system_context: Option<&'a str>,
    pub model: Option<&'a str>,
    pub resume_session_id: Option<&'a str>,
    pub mcp: Option<(&'a str, &'a str)>,
    pub tool_integration_mode: &'a str,
    pub permission_mode: AiPermissionMode,
}

fn config(request: &OpenCodeRequest<'_>) -> Result<Value, String> {
    // A native question grants no general tool permission. Skills can ask
    // for individual shell actions, never inherit unrestricted shell access.
    let mut permissions = json!({"*":"deny","question":"allow","edit":"deny","webfetch":"deny","bash":"deny","external_directory":"deny"});
    let mut mcp = json!({});
    if request.tool_integration_mode == "mcp" {
        if let Some((url, key)) = request.mcp {
            let valid = url
                .strip_prefix("http://127.0.0.1:")
                .and_then(|s| s.strip_suffix("/mcp"))
                .and_then(|s| s.parse::<u16>().ok())
                .is_some_and(|port| port != 0 && format!("http://127.0.0.1:{port}/mcp") == url);
            if !valid || key.is_empty() || key.chars().any(char::is_control) {
                return Err("Invalid local MCP endpoint".into());
            }
            mcp["netcatty"] = json!({"type":"remote","url":url,"enabled":true,"oauth":false,"headers":{"Authorization":format!("Bearer {key}")}});
            permissions["netcatty_*"] = json!("allow");
        }
    } else if request.tool_integration_mode == "skills"
        && request.permission_mode != AiPermissionMode::Observer
    {
        permissions["bash"] = json!("ask");
    }
    let mut config =
        json!({"share":"disabled","autoupdate":false,"permission":permissions,"mcp":mcp});
    if let Some(model) = request.model.filter(|s| !s.trim().is_empty()) {
        config["model"] = json!(model);
    }
    Ok(config)
}

fn valid_id(id: &str) -> bool {
    !id.trim().is_empty()
        && id.len() <= 512
        && !matches!(id, "." | "..")
        && !id.chars().any(char::is_control)
}

async fn ready(
    stdout: &mut BufReader<tokio::process::ChildStdout>,
    base: &str,
) -> Result<(), String> {
    let mut limited = stdout.take(65536);
    let mut line = String::new();
    let expected = format!("opencode server listening on {base}");
    loop {
        line.clear();
        limited.read_line(&mut line).await.map_err(|_| INVALID)?;
        if !line.ends_with('\n') {
            return Err("OpenCode did not announce a local listener".into());
        }
        if line.starts_with("opencode server listening") {
            let line = line.trim_end_matches(['\r', '\n']);
            return if line == expected || line == format!("{expected}/") {
                Ok(())
            } else {
                Err("Unexpected OpenCode listener".into())
            };
        }
    }
}

pub async fn run_opencode_turn(
    request: OpenCodeRequest<'_>,
    cancel: &CancellationToken,
    events: Option<&Sender<AiStreamChunk>>,
    on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
) -> Result<ExternalAgentTurn, String> {
    if cancel.is_cancelled() || events.is_some_and(Sender::is_closed) {
        return Err(CANCELLED.into());
    }
    if !Path::new(request.command).is_absolute()
        || !request.cwd.is_absolute()
        || request.resume_session_id.is_some_and(|id| !valid_id(id))
    {
        return Err("Invalid OpenCode launch".into());
    }
    let directory = request.cwd.to_str().ok_or("Invalid OpenCode directory")?;
    let config = config(&request)?;
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|_| HTTP_ERROR)?;
    let port = listener.local_addr().map_err(|_| HTTP_ERROR)?.port();
    let base = format!("http://127.0.0.1:{port}");
    let api = Api::new(&base, directory)?;
    let args = [
        "serve".to_owned(),
        "--hostname=127.0.0.1".to_owned(),
        format!("--port={port}"),
    ];
    let env = [
        ("OPENCODE_SERVER_USERNAME".into(), "opencode".into()),
        ("OPENCODE_SERVER_PASSWORD".into(), api.password.clone()),
        ("OPENCODE_CONFIG_CONTENT".into(), config.to_string()),
    ];
    drop(listener);
    let mut child = Process::spawn_with_env(request.command, &args, request.cwd, &env)?;
    let mut stdout = BufReader::new(child.0.stdout.take().ok_or("Missing OpenCode stdout")?);
    let mut session = None;
    let result = tokio::select! {
        biased;
        _ = cancel.cancelled()=>Err(CANCELLED.into()),
        _ = async {if let Some(tx)=events {tx.closed().await}else{std::future::pending::<()>().await}}=>Err(CANCELLED.into()),
        result=async {
            timeout(Duration::from_secs(if cfg!(windows){60}else{30}),ready(&mut stdout,&base)).await.map_err(|_|"OpenCode startup timed out")??;
            let mut sink=tokio::io::sink();
            tokio::select!{
                result=api.turn(&request,&mut session,events,on_thread)=>result,
                _=tokio::io::copy(&mut stdout,&mut sink)=>Err("OpenCode exited before completing the turn".into()),
            }
        }=>result,
    };
    if result.is_err() {
        if let Some(id) = session.as_deref() {
            let _ = timeout(
                Duration::from_millis(500),
                api.post(&["session", id, "abort"], None),
            )
            .await;
        }
    }
    child.interrupt();
    child.stop(true).await;
    result
}
