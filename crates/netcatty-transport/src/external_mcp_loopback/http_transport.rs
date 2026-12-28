//! Zero-new-dep HTTP/1.1 Streamable HTTP `/mcp` transport over `tokio::net::TcpStream`
//! (matching `electron/bridges/externalMcp/httpServer.cjs`).

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use parking_lot::RwLock;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::http_security::{
    read_bearer_token, tokens_equal, validate_listener_host, validate_listener_origin,
    EXTERNAL_MCP_HTTP_PATH, MAX_BODY_BYTES,
};
use super::privacy::Policy;
use super::progressive::{
    apply_load_toolset, initial_loaded_tools, tools_for_session, LOADER_TOOL_NAME,
};
use super::ExternalMcpToolDispatcher;

pub(crate) struct McpHttpSession {
    pub(crate) loaded_tools: HashSet<String>,
    pub(crate) last_activity: Instant,
    pub(crate) in_flight: usize,
}

pub(crate) struct HttpServerState {
    pub(crate) listen_addr: SocketAddr,
    pub(crate) ended: tokio_util::sync::CancellationToken,
    pub(crate) enabled: Arc<AtomicBool>,
    pub(crate) token: Arc<RwLock<Zeroizing<String>>>,
    pub(crate) privacy: Arc<RwLock<Arc<Policy>>>,
    pub(crate) sessions: Arc<RwLock<HashMap<String, McpHttpSession>>>,
    pub(crate) dispatcher: Arc<RwLock<Option<Arc<dyn ExternalMcpToolDispatcher>>>>,
    pub(crate) last_activity: Arc<RwLock<Instant>>,
    pub(crate) in_flight: Arc<AtomicUsize>,
}

// Disabling or rebinding a listener drops the dispatch future mid-call.
// The private listener and its idle watchdog still share these counters.
struct InFlight<'a> {
    state: &'a HttpServerState,
    sid: &'a str,
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        if let Some(session) = self.state.sessions.write().get_mut(self.sid) {
            session.in_flight -= 1;
            session.last_activity = Instant::now();
        }
        self.state.in_flight.fetch_sub(1, Ordering::SeqCst);
    }
}

struct ParsedHttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
    close_after: bool,
}

enum ReadError {
    Eof,
    BadRequest(&'static str),
    PayloadTooLarge,
}

async fn write_http_response(
    writer: &mut (impl AsyncWriteExt + Unpin),
    status_code: u16,
    reason: &str,
    extra_headers: &[(&str, String)],
    body: &[u8],
    close: bool,
) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status_code} {reason}\r\nCache-Control: no-store\r\nContent-Length: {}\r\n",
        body.len()
    );
    if !body.is_empty() {
        head.push_str("Content-Type: application/json\r\n");
    }
    head.push_str(if close {
        "Connection: close\r\n"
    } else {
        "Connection: keep-alive\r\n"
    });
    for (k, v) in extra_headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    writer.write_all(head.as_bytes()).await?;
    if !body.is_empty() {
        writer.write_all(body).await?;
    }
    writer.flush().await
}

fn json_rpc_error_bytes(id: Value, code: i64, message: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    }))
    .unwrap_or_default()
}

async fn read_http_request<R: AsyncBufReadExt + AsyncReadExt + Unpin>(
    reader: &mut R,
) -> Result<ParsedHttpRequest, ReadError> {
    let mut request_line = String::new();
    let n = reader
        .read_line(&mut request_line)
        .await
        .map_err(|_| ReadError::Eof)?;
    if n == 0 {
        return Err(ReadError::Eof);
    }
    let trimmed = request_line.trim_end_matches(&['\r', '\n'][..]);
    let mut parts = trimmed.split_whitespace();
    let method = parts
        .next()
        .ok_or(ReadError::BadRequest("Malformed request line"))?
        .to_string();
    let raw_target = parts
        .next()
        .ok_or(ReadError::BadRequest("Malformed request line"))?;
    let path = raw_target
        .split('?')
        .next()
        .unwrap_or(raw_target)
        .to_string();
    let version = parts.next().unwrap_or("HTTP/1.1");

    let mut headers = HashMap::new();
    let mut header_count = 0usize;
    loop {
        let mut line = String::new();
        let bytes = reader
            .read_line(&mut line)
            .await
            .map_err(|_| ReadError::Eof)?;
        if bytes == 0 {
            return Err(ReadError::Eof);
        }
        let line = line.trim_end_matches(&['\r', '\n'][..]);
        if line.is_empty() {
            break;
        }
        header_count += 1;
        if header_count > 128 {
            return Err(ReadError::BadRequest("Too many headers"));
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let close_after = version.eq_ignore_ascii_case("HTTP/1.0")
        || headers
            .get("connection")
            .is_some_and(|v| v.to_ascii_lowercase().contains("close"));

    let is_chunked = headers
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));

    let body = if is_chunked {
        let mut buf = Vec::new();
        loop {
            let mut size_line = String::new();
            let n = reader
                .read_line(&mut size_line)
                .await
                .map_err(|_| ReadError::BadRequest("Invalid chunk header"))?;
            if n == 0 {
                return Err(ReadError::BadRequest("Truncated chunked body"));
            }
            let size_hex = size_line
                .trim()
                .split(';')
                .next()
                .unwrap_or("")
                .trim();
            let chunk_len = usize::from_str_radix(size_hex, 16)
                .map_err(|_| ReadError::BadRequest("Invalid chunk size"))?;
            if chunk_len == 0 {
                // Consume trailing CRLF / trailers
                loop {
                    let mut trailer = String::new();
                    let tn = reader.read_line(&mut trailer).await.unwrap_or(0);
                    if tn == 0 || trailer == "\r\n" || trailer == "\n" {
                        break;
                    }
                }
                break;
            }
            if buf.len().saturating_add(chunk_len) > MAX_BODY_BYTES {
                return Err(ReadError::PayloadTooLarge);
            }
            let old_len = buf.len();
            buf.resize(old_len + chunk_len, 0);
            reader
                .read_exact(&mut buf[old_len..])
                .await
                .map_err(|_| ReadError::BadRequest("Truncated chunk data"))?;
            let mut crlf = [0u8; 2];
            let _ = reader.read_exact(&mut crlf).await;
        }
        buf
    } else if let Some(len_str) = headers.get("content-length") {
        let len = len_str
            .parse::<usize>()
            .map_err(|_| ReadError::BadRequest("Invalid Content-Length"))?;
        if len > MAX_BODY_BYTES {
            return Err(ReadError::PayloadTooLarge);
        }
        let mut buf = vec![0u8; len];
        if len > 0 {
            reader
                .read_exact(&mut buf)
                .await
                .map_err(|_| ReadError::BadRequest("Truncated request body"))?;
        }
        buf
    } else {
        Vec::new()
    };

    Ok(ParsedHttpRequest {
        method,
        path,
        headers,
        body,
        close_after,
    })
}

async fn redact_text(privacy: &Arc<RwLock<Arc<Policy>>>, text: String) -> String {
    checked_text(privacy, text).await.unwrap_or_else(|| "[REDACTED]".to_owned())
}

async fn checked_text(privacy: &Arc<RwLock<Arc<Policy>>>, text: String) -> Option<String> {
    let policy = privacy.read().clone();
    let snapshot = policy.clone();
    let privacy_ref = privacy.clone();
    let res = tokio::task::spawn_blocking(move || snapshot.redact(&text)).await;
    match res {
        Ok(Some(clean)) if Arc::ptr_eq(&policy, &privacy_ref.read()) => Some(clean),
        _ => None,
    }
}

async fn redact_value(privacy: &Arc<RwLock<Arc<Policy>>>, val: Value) -> Value {
    match val {
        Value::String(s) => Value::String(redact_text(privacy, s).await),
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(Box::pin(redact_value(privacy, item)).await);
            }
            Value::Array(out)
        }
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k, Box::pin(redact_value(privacy, v)).await);
            }
            Value::Object(out)
        }
        other => other,
    }
}

// A substituted error marker in an otherwise successful file read could
// overwrite a redirected file. Keep actual matches masked, but fail the
// operation when the privacy policy cannot process the whole string.
async fn redact_tool_result(
    privacy: &Arc<RwLock<Arc<Policy>>>,
    name: &str,
    mut value: Value,
) -> Result<Value, String> {
    if name == "sftp_read_file" {
        if let Some(Value::String(text)) = value.get_mut("content") {
            let text = std::mem::take(text);
            value["content"] = Value::Null;
            let mut clean = redact_value(privacy, value).await;
            let content = checked_text(privacy, text)
                .await
                .ok_or("SFTP file content could not be processed by the privacy policy.")?;
            clean["content"] = Value::String(content);
            return Ok(clean);
        }
    }
    Ok(redact_value(privacy, value).await)
}

pub(crate) async fn serve_http_connection(
    stream: TcpStream,
    state: Arc<HttpServerState>,
) -> std::io::Result<()> {
    let (read_half, mut writer) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    loop {
        let req = match read_http_request(&mut reader).await {
            Ok(req) => req,
            Err(ReadError::Eof) => break,
            Err(ReadError::BadRequest(msg)) => {
                let body = json_rpc_error_bytes(Value::Null, -32700, msg);
                let _ = write_http_response(&mut writer, 400, "Bad Request", &[], &body, true).await;
                break;
            }
            Err(ReadError::PayloadTooLarge) => {
                let body = json_rpc_error_bytes(Value::Null, -32000, "Payload too large");
                let _ = write_http_response(
                    &mut writer,
                    413,
                    "Payload Too Large",
                    &[],
                    &body,
                    true,
                )
                .await;
                break;
            }
        };

        let close = req.close_after;

        // 1. Path check
        if req.path != EXTERNAL_MCP_HTTP_PATH {
            let body = json_rpc_error_bytes(Value::Null, -32000, "Not Found");
            write_http_response(&mut writer, 404, "Not Found", &[], &body, close).await?;
            if close {
                break;
            }
            continue;
        }

        // 2. Enabled check
        if !state.enabled.load(Ordering::SeqCst) {
            let body = json_rpc_error_bytes(
                Value::Null,
                -32000,
                "External MCP is disabled. Re-enable it in Netcatty Settings -> AI.",
            );
            write_http_response(&mut writer, 503, "Service Unavailable", &[], &body, close).await?;
            if close {
                break;
            }
            continue;
        }

        // 3. Bearer auth check (constant-time)
        let presented = read_bearer_token(req.headers.get("authorization").map(String::as_str))
            .unwrap_or("");
        let expected = state.token.read().clone();
        if !tokens_equal(presented, expected.as_str()) {
            let body = json_rpc_error_bytes(Value::Null, -32001, "Unauthorized");
            write_http_response(
                &mut writer,
                401,
                "Unauthorized",
                &[("WWW-Authenticate", "Bearer".into())],
                &body,
                close,
            )
            .await?;
            if close {
                break;
            }
            continue;
        }

        // 4. Host / Origin validation
        if let Err(msg) = validate_listener_host(
            req.headers.get("host").map(String::as_str),
            state.listen_addr,
        ) {
            let body = json_rpc_error_bytes(Value::Null, -32000, msg);
            write_http_response(&mut writer, 421, "Misdirected Request", &[], &body, close).await?;
            if close {
                break;
            }
            continue;
        }
        if let Err(msg) = validate_listener_origin(
            req.headers.get("origin").map(String::as_str),
            state.listen_addr,
        ) {
            let body = json_rpc_error_bytes(Value::Null, -32000, msg);
            write_http_response(&mut writer, 403, "Forbidden", &[], &body, close).await?;
            if close {
                break;
            }
            continue;
        }

        *state.last_activity.write() = Instant::now();

        // 5. Method dispatch
        match req.method.as_str() {
            "DELETE" => {
                let Some(sid) = req.headers.get("mcp-session-id") else {
                    let body = json_rpc_error_bytes(Value::Null, -32000, "Missing Mcp-Session-Id");
                    write_http_response(&mut writer, 400, "Bad Request", &[], &body, close).await?;
                    if close {
                        break;
                    }
                    continue;
                };
                if state.sessions.write().remove(sid).is_some() {
                    write_http_response(&mut writer, 204, "No Content", &[], &[], close).await?;
                } else {
                    let body = json_rpc_error_bytes(Value::Null, -32000, "Session not found");
                    write_http_response(&mut writer, 404, "Not Found", &[], &body, close).await?;
                }
            }
            "POST" => {
                let rpc: Value = match serde_json::from_slice(&req.body) {
                    Ok(v) => v,
                    Err(_) => {
                        let body = json_rpc_error_bytes(Value::Null, -32700, "Parse error");
                        write_http_response(&mut writer, 400, "Bad Request", &[], &body, close)
                            .await?;
                        if close {
                            break;
                        }
                        continue;
                    }
                };
                let method = rpc.get("method").and_then(Value::as_str).unwrap_or("");
                let id = rpc.get("id").cloned();

                if method == "initialize" {
                    let sid = Uuid::new_v4().to_string();
                    // A rotation can occur during JSON parsing. Keep the read
                    // guard through insertion, in the same lock order as rotate_token.
                    let registered = {
                        let token = state.token.read();
                        let mut sessions = state.sessions.write();
                        if !state.ended.is_cancelled() && tokens_equal(presented, token.as_str()) {
                            sessions.insert(
                                sid.clone(),
                                McpHttpSession {
                                    loaded_tools: initial_loaded_tools(),
                                    last_activity: Instant::now(),
                                    in_flight: 0,
                                },
                            );
                            true
                        } else {
                            false
                        }
                    };
                    if !registered {
                        let body = json_rpc_error_bytes(Value::Null, -32001, "Unauthorized");
                        write_http_response(&mut writer, 401, "Unauthorized", &[], &body, true).await?;
                        break;
                    }
                    let proto = rpc
                        .pointer("/params/protocolVersion")
                        .and_then(Value::as_str)
                        .unwrap_or("2025-03-26");
                    let resp = json!({
                        "jsonrpc": "2.0",
                        "id": id.unwrap_or(Value::Null),
                        "result": {
                            "protocolVersion": proto,
                            "capabilities": {
                                "tools": { "listChanged": true },
                                "resources": {}
                            },
                            "serverInfo": {
                                "name": "netcatty-remote-hosts",
                                "version": env!("CARGO_PKG_VERSION")
                            }
                        }
                    });
                    let bytes = serde_json::to_vec(&resp).unwrap_or_default();
                    write_http_response(
                        &mut writer,
                        200,
                        "OK",
                        &[("Mcp-Session-Id", sid)],
                        &bytes,
                        close,
                    )
                    .await?;
                    if close {
                        break;
                    }
                    continue;
                }

                // All non-initialize POST requests require a valid Mcp-Session-Id.
                let Some(sid) = req.headers.get("mcp-session-id").cloned() else {
                    let body = json_rpc_error_bytes(
                        id.unwrap_or(Value::Null),
                        -32000,
                        "Missing Mcp-Session-Id header",
                    );
                    write_http_response(&mut writer, 400, "Bad Request", &[], &body, close).await?;
                    if close {
                        break;
                    }
                    continue;
                };
                let found = {
                    let mut sessions = state.sessions.write();
                    if let Some(sess) = sessions.get_mut(&sid) {
                        sess.last_activity = Instant::now();
                        sess.in_flight += 1;
                        true
                    } else {
                        false
                    }
                };
                if !found {
                    let body = json_rpc_error_bytes(
                        id.unwrap_or(Value::Null),
                        -32000,
                        "Session not found or expired",
                    );
                    write_http_response(&mut writer, 404, "Not Found", &[], &body, close).await?;
                    if close {
                        break;
                    }
                    continue;
                }
                state.in_flight.fetch_add(1, Ordering::SeqCst);
                let request = InFlight { state: &state, sid: &sid };

                // JSON-RPC notifications (no "id") return 202 Accepted.
                if id.is_none() || method == "notifications/initialized" {
                    drop(request);
                    write_http_response(&mut writer, 202, "Accepted", &[], &[], close).await?;
                    if close {
                        break;
                    }
                    continue;
                }

                let rpc_id = id.unwrap_or(Value::Null);
                let response_json = match method {
                    "ping" => json!({"jsonrpc": "2.0", "id": rpc_id, "result": {}}),
                    "tools/list" => {
                        let tools = state
                            .sessions
                            .read()
                            .get(&sid)
                            .map(|s| tools_for_session(&s.loaded_tools))
                            .unwrap_or_default();
                        json!({"jsonrpc": "2.0", "id": rpc_id, "result": { "tools": tools }})
                    }
                    "tools/call" => {
                        let name = rpc
                            .pointer("/params/name")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let args = rpc
                            .pointer("/params/arguments")
                            .cloned()
                            .unwrap_or_else(|| json!({}));

                        if name == LOADER_TOOL_NAME {
                            let toolset = args.get("toolset").and_then(Value::as_str).unwrap_or("");
                            let res = state
                                .sessions
                                .write()
                                .get_mut(&sid)
                                .ok_or_else(|| "Session not found".to_string())
                                .and_then(|s| apply_load_toolset(&mut s.loaded_tools, toolset));
                            match res {
                                Ok(val) => json!({
                                    "jsonrpc": "2.0",
                                    "id": rpc_id,
                                    "result": {
                                        "content": [{ "type": "text", "text": val.to_string() }]
                                    }
                                }),
                                Err(err) => json!({
                                    "jsonrpc": "2.0",
                                    "id": rpc_id,
                                    "result": {
                                        "isError": true,
                                        "content": [{ "type": "text", "text": err }]
                                    }
                                }),
                            }
                        } else {
                            let dispatcher = state.dispatcher.read().clone();
                            let allowed = state.sessions.read().get(&sid)
                                .is_some_and(|session| session.loaded_tools.contains(name));
                            let control = matches!(name,"cancel"|"resume")
                                && dispatcher.as_ref().is_some_and(|d|d.supports_chat_controls());
                            let outcome = if !allowed && !control && name != "echo" {
                                Err("Tool unavailable. Load its toolset first.".to_owned())
                            } else if let Some(disp) = dispatcher {
                                disp.call_tool(&sid, name, args).await
                            } else if name == "echo" {
                                // Fallback echo for unit tests without a shell dispatcher.
                                let text = args
                                    .get("text")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string();
                                Ok(Value::String(text))
                            } else {
                                Err(format!("Tool '{name}' is unavailable: no active Netcatty dispatcher"))
                            };
                            let outcome = match outcome {
                                Ok(value) => redact_tool_result(&state.privacy, name, value).await,
                                Err(err) => Err(err),
                            };
                            match outcome {
                                Ok(clean) => {
                                    let text = match clean {
                                        Value::String(s) => s,
                                        other => other.to_string(),
                                    };
                                    // Move large strings instead of duplicating file data in json!.
                                    let mut response = json!({
                                        "jsonrpc": "2.0",
                                        "id": rpc_id,
                                        "result": {
                                            "content": [{ "type": "text" }]
                                        }
                                    });
                                    response["result"]["content"][0]["text"] = Value::String(text);
                                    response
                                }
                                Err(err) => {
                                    let clean = redact_text(&state.privacy, err).await;
                                    json!({
                                        "jsonrpc": "2.0",
                                        "id": rpc_id,
                                        "result": {
                                            "isError": true,
                                            "content": [{ "type": "text", "text": clean }]
                                        }
                                    })
                                }
                            }
                        }
                    }
                    "resources/list" => json!({
                        "jsonrpc": "2.0",
                        "id": rpc_id,
                        "result": {
                            "resources": [{
                                "uri": "netcatty://context",
                                "name": "environment",
                                "description": "Active Netcatty terminal sessions and environment context",
                                "mimeType": "application/json"
                            }]
                        }
                    }),
                    "resources/read" => {
                        let uri = rpc
                            .pointer("/params/uri")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if uri != "netcatty://context" {
                            json!({
                                "jsonrpc": "2.0",
                                "id": rpc_id,
                                "error": { "code": -32602, "message": format!("Unknown resource URI: {uri}") }
                            })
                        } else {
                            let dispatcher = state.dispatcher.read().clone();
                            let raw = if let Some(disp) = dispatcher {
                                disp.call_tool(&sid, "get_environment", json!({}))
                                    .await
                                    .unwrap_or_else(|e| json!({"error": e}))
                            } else {
                                json!({"sessions": []})
                            };
                            let clean = redact_value(&state.privacy, raw).await;
                            json!({
                                "jsonrpc": "2.0",
                                "id": rpc_id,
                                "result": {
                                    "contents": [{
                                        "uri": "netcatty://context",
                                        "mimeType": "application/json",
                                        "text": clean.to_string()
                                    }]
                                }
                            })
                        }
                    }
                    _ => json!({
                        "jsonrpc": "2.0",
                        "id": rpc_id,
                        "error": { "code": -32601, "message": format!("Method not found: {method}") }
                    }),
                };

                *state.last_activity.write() = Instant::now();
                drop(request);

                let bytes = serde_json::to_vec(&response_json).unwrap_or_default();
                write_http_response(&mut writer, 200, "OK", &[], &bytes, close).await?;
            }
            _ => {
                let body = json_rpc_error_bytes(Value::Null, -32000, "Method Not Allowed");
                write_http_response(
                    &mut writer,
                    405,
                    "Method Not Allowed",
                    &[("Allow", "POST, DELETE".into())],
                    &body,
                    close,
                )
                .await?;
            }
        }

        if close {
            break;
        }
    }
    Ok(())
}
