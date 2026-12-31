//! Local stdio and CLI clients share the same authenticated server, privacy
//! policy and approval path. Credentials never appear in argv or diagnostics.
use super::{http_security::MAX_BODY_BYTES, progressive};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, BufRead, IsTerminal, Read, Write},
    time::Duration,
};
use zeroize::Zeroizing;

#[path = "cli_output.rs"]
mod output;

struct Client {
    http: reqwest::Client,
    url: String,
    token: Zeroizing<String>,
    sid: Option<String>,
}

impl Client {
    fn new(port: u16, token: String) -> Result<Self, String> {
        if port < 1024 || token.is_empty() {
            return Err("Missing local MCP endpoint or token".into());
        }
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(600))
            .build()
            .map_err(|_| "Unable to create local client")?;
        Ok(Self {
            http,
            url: format!("http://127.0.0.1:{port}/mcp"),
            token: Zeroizing::new(token),
            sid: None,
        })
    }

    fn matches_endpoint(&self, port: u16, token: &str) -> bool {
        self.token.as_str() == token && self.url == format!("http://127.0.0.1:{port}/mcp")
    }

    async fn close(&mut self) {
        if let Some(sid) = self.sid.take() {
            let _ = self
                .http
                .delete(&self.url)
                .bearer_auth(self.token.as_str())
                .header("Mcp-Session-Id", sid)
                .send()
                .await;
        }
    }

    async fn send(&mut self, msg: &Value) -> Result<Option<Value>, String> {
        let init = msg["method"] == "initialize";
        if init && self.sid.is_some() {
            return Err("Already initialized".into());
        }
        let mut req = self
            .http
            .post(&self.url)
            .bearer_auth(self.token.as_str())
            .json(msg);
        if let Some(sid) = &self.sid {
            req = req.header("Mcp-Session-Id", sid);
        }
        let mut res = req
            .send()
            .await
            .map_err(|_| "Local Netcatty server unavailable")?;
        if !res.status().is_success() {
            return Err(format!("Netcatty returned HTTP {}", res.status()));
        }
        if init {
            self.sid = Some(
                res.headers()
                    .get("Mcp-Session-Id")
                    .and_then(|s| s.to_str().ok())
                    .ok_or("Missing MCP session")?
                    .to_owned(),
            );
        }
        if res.status() == 202 {
            return Ok(None);
        }
        let mut buf = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|_| "Incomplete MCP reply")? {
            if buf.len() + chunk.len() > 16 * 1024 * 1024 {
                return Err(
                    if msg.pointer("/params/name").and_then(Value::as_str) == Some("sftp_read_file")
                    {
                        "Encoded SFTP reply exceeds the 16 MiB MCP limit. Use sftp download for large files.".into()
                    } else {
                        "MCP reply too large".into()
                    },
                );
            }
            buf.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&buf)
            .map(Some)
            .map_err(|_| "Invalid MCP response".into())
    }

    async fn stdio(
        &mut self,
        mut input: impl BufRead,
        mut output: impl Write,
        args: &[String],
    ) -> Result<(), String> {
        let profile = !args.is_empty();
        let mut initialization = None;
        let mut toolsets = BTreeSet::<String>::new();
        loop {
            let mut line = Vec::new();
            if input
                .by_ref()
                .take((MAX_BODY_BYTES + 1) as u64)
                .read_until(b'\n', &mut line)
                .map_err(|_| "stdio input unavailable")?
                == 0
            {
                return Ok(());
            }
            if line.len() > MAX_BODY_BYTES {
                return Err("MCP request too large".into());
            }
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let msg: Value =
                serde_json::from_slice(&line).map_err(|_| "Invalid JSON-RPC request")?;
            let result = async {
                if profile {
                    // A client can keep its stdio child alive across a desktop restart.
                    // Establish a fresh session before dispatch; never replay a tool call.
                    let (port, token) = connection(true, args).await?;
                    if !self.matches_endpoint(port, &token) {
                        let mut next = Client::new(port, token)?;
                        if let Some(init) = &initialization {
                            next.send(init).await?;
                            next.send(
                                &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
                            )
                            .await?;
                            // Only request metadata. The new session decides which tools
                            // are available; a removed set must not block core requests.
                            for name in &toolsets {
                                next.send(&json!({"jsonrpc":"2.0","id":2,"method":"tools/call",
                                    "params":{"name":progressive::LOADER_TOOL_NAME,"arguments":{"toolset":name}}}))
                                    .await?;
                            }
                        }
                        *self = next;
                    }
                }
                self.send(&msg).await
            }
            .await;
            if msg.get("id").is_none() {
                continue;
            }
            let reply = match result {
                Ok(Some(v)) => v,
                Ok(None) => continue,
                Err(e) => {
                    json!({"jsonrpc":"2.0","id":msg["id"],"error":{"code":-32000,"message":e}})
                }
            };
            if profile && reply["result"].is_object() && reply["result"]["isError"] != true {
                if msg["method"] == "initialize" {
                    initialization = Some(msg);
                } else if msg["method"] == "tools/call"
                    && msg["params"]["name"] == progressive::LOADER_TOOL_NAME
                {
                    if let Some(name) = msg["params"]["arguments"]["toolset"].as_str() {
                        toolsets.insert(name.to_owned());
                    }
                }
            }
            writeln!(output, "{reply}")
                .and_then(|_| output.flush())
                .map_err(|_| "stdio output unavailable")?;
        }
    }

    async fn call(&mut self, name: &str, args: Value, id: u32) -> Result<Value, String> {
        let res = self
            .send(&json!({"jsonrpc":"2.0","method":"tools/call","id":id,
            "params":{"name":name,"arguments":args}}))
            .await?
            .ok_or("Missing tool reply")?;
        if let Some(err) = res["error"]["message"].as_str() {
            return Err(err.to_owned());
        }
        let text = res["result"]["content"][0]["text"]
            .as_str()
            .ok_or("Missing tool output")?;
        let value =
            serde_json::from_str::<Value>(text).unwrap_or_else(|_| Value::String(text.to_owned()));
        if res["result"]["isError"] == true || value["ok"] == false {
            return Err(text.to_owned());
        }
        Ok(value)
    }

    async fn execute(&mut self, name: &str, args: Value) -> Result<Value, String> {
        self.send(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}})).await?;
        self.send(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
            .await?;
        if name == "status" {
            // Only count sessions visible through this caller's scoped read.
            // A denied or unavailable environment does not invalidate the handshake.
            let mut status = json!({"ok":true,"connected":true});
            if let Ok(env) = self.call("get_environment", json!({}), 2).await {
                if let Some(hosts) = env["hosts"].as_array() {
                    status["sessionCount"] = hosts.len().into();
                }
            }
            return Ok(status);
        }
        if name == "session" {
            let id = args["sessionId"].as_str().ok_or("--session is required")?;
            let env = self.call("get_environment", json!({}), 2).await?;
            return env["hosts"]
                .as_array()
                .and_then(|rows| rows.iter().find(|r| r["sessionId"] == id))
                .cloned()
                .ok_or_else(|| "Session not in scope".into());
        }
        if let Some(set) = progressive::TOOLSET_NAMES
            .iter()
            .find(|s| progressive::toolset_members(s).is_some_and(|m| m.contains(&name)))
        {
            self.call(progressive::LOADER_TOOL_NAME, json!({"toolset":set}), 2)
                .await?;
        }
        if name == "get_environment" && args.get("scopedSessionIds").is_some() {
            let ids = args["scopedSessionIds"].as_array().ok_or("Invalid scope")?;
            let mut env = self.call(name, json!({}), 3).await?;
            if let Some(hosts) = env["hosts"].as_array_mut() {
                hosts.retain(|row| ids.contains(&row["sessionId"]));
                let count = hosts.len();
                let tunnels = hosts
                    .iter()
                    .flat_map(|h| h["activePortForwards"].as_array().into_iter().flatten())
                    .filter_map(|r| r["ruleId"].as_str().map(str::to_owned))
                    .collect::<std::collections::HashSet<_>>();
                env["hostCount"] = count.into();
                if let Some(rows) = env["activePortForwardTunnels"].as_array_mut() {
                    rows.retain(|v| {
                        v["tunnelId"]
                            .as_str()
                            .is_some_and(|id| tunnels.contains(id))
                    });
                }
            }
            return Ok(env);
        }
        self.call(name, args, 3).await
    }
}

pub fn is_command_tool(name: &str) -> bool {
    static COMMANDS: std::sync::LazyLock<BTreeMap<String, String>> =
        std::sync::LazyLock::new(catalog);
    COMMANDS.values().any(|v| v == name)
}

fn capabilities() -> &'static [Value] {
    static ROWS: std::sync::LazyLock<Vec<Value>> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("cli_capabilities.json"))
            .expect("Electron CLI capabilities")
    });
    &ROWS
}

pub(super) fn bypasses_cancel(name: &str) -> bool {
    static READS: std::sync::LazyLock<std::collections::HashSet<String>> =
        std::sync::LazyLock::new(|| {
            let commands = catalog();
            capabilities()
                .iter()
                .filter(|r| r["policy"]["bypassesChatCancel"] == true)
                .filter_map(|r| {
                    commands
                        .get(
                            &r["command"]
                                .as_array()?
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(" "),
                        )
                        .cloned()
                })
                .collect()
        });
    READS.contains(name)
}

fn catalog() -> BTreeMap<String, String> {
    let mut map: BTreeMap<String, String> =
        serde_json::from_str(include_str!("cli_commands.json")).expect("checked CLI command map");
    map.insert("attachment list".into(), "list_attachments".into());
    map.insert("attachment read".into(), "read_attachment".into());
    for name in ["status", "session", "cancel", "resume"] {
        map.insert(name.into(), name.into());
    }
    map
}

type Command = (String, Value, output::Output);

// Electron parses --offset with Number() and slices at an integer index.
// Preserve ordinary u64 positions exactly, including large job offsets.
fn poll_offset(raw: &str) -> u64 {
    let raw = raw.trim();
    if let Ok(offset) = raw.parse::<u64>() {
        return offset;
    }
    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0b", 2),
        ("0B", 2),
        ("0o", 8),
        ("0O", 8),
    ] {
        if let Some(value) = raw.strip_prefix(prefix) {
            return u64::from_str_radix(value, radix).unwrap_or_default();
        }
    }
    raw.parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && *n > 0.0)
        .map_or(0, |n| n as u64)
}

fn parse(args: &[String]) -> Result<Command, String> {
    parse_with_input(args, io::stdin().lock(), io::stdin().is_terminal())
}

fn parse_with_input(args: &[String], input: impl Read, tty: bool) -> Result<Command, String> {
    let mut json = false;
    let mut narrowed = Vec::new();
    let mut stdin_field = None;
    let mut cmd = Vec::new();
    let mut fields = json!({});
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--new-tab" => fields["newTab"] = true.into(),
            "--scope-session" => {
                let id = it
                    .next()
                    .filter(|id| !id.trim().is_empty())
                    .ok_or("Missing scope session")?;
                narrowed.push(id.clone());
            }
            "--content-stdin" | "--documents-stdin" => {
                let key = if arg == "--content-stdin" {
                    "content"
                } else {
                    "documents"
                };
                if stdin_field.replace(key).is_some() {
                    return Err("Choose a single note stdin flag".into());
                }
            }
            "--" => {
                let command = it.next().ok_or("Missing command after --.")?;
                if it.next().is_some() {
                    return Err("Expected exactly one shell-ready command string after --. Preserve quoting in a single argument.".into());
                }
                fields["command"] = command.clone().into();
                break;
            }
            "--args" => {
                let obj: Value = serde_json::from_str(it.next().ok_or("Expected JSON object")?)
                    .map_err(|_| "Malformed JSON")?;
                fields
                    .as_object_mut()
                    .unwrap()
                    .extend(obj.as_object().ok_or("Expected JSON object")?.clone());
            }
            flag if flag.starts_with("--") => {
                let field = match flag {
                    "--session" => "sessionId".to_owned(),
                    "--job" => "jobId".to_owned(),
                    "--chat-session" | "--chat-session-id" | "--token" => {
                        return Err("Scope and credentials cannot be set by command flags".into());
                    }
                    _ => {
                        let mut parts = flag[2..].split('-');
                        let mut s = parts.next().unwrap_or_default().to_owned();
                        for part in parts {
                            let mut chars = part.chars();
                            if let Some(c) = chars.next() {
                                s.push(c.to_ascii_uppercase());
                                s.extend(chars)
                            }
                        }
                        s
                    }
                };
                let v = it
                    .next()
                    .ok_or_else(|| format!("Missing value for {flag}"))?;
                fields[&field] = match field.as_str() {
                    // Electron forwards --offset only for background job polling.
                    "offset" if cmd.first() == Some(&"sftp") => continue,
                    "offset" if cmd.first() == Some(&"job-poll") => poll_offset(v).into(),
                    "maxBytes" | "offset" | "maxChars" | "expectedUpdatedAt" | "limit" | "wait"
                    | "variables" | "tags" | "targets" | "scriptIds" | "documents"
                    | "linkedHostIds" => {
                        serde_json::from_str(v).map_err(|_| format!("Invalid value for {flag}"))?
                    }
                    _ => Value::String(v.clone()),
                };
            }
            _ => cmd.push(arg.as_str()),
        }
    }
    let tool = catalog()
        .remove(&cmd.join(" "))
        .ok_or("Unknown command. See capabilities --json")?;
    if !narrowed.is_empty() {
        if fields["sessionId"]
            .as_str()
            .is_some_and(|id| !narrowed.iter().any(|allowed| allowed == id))
        {
            return Err("Session not in requested scope".into());
        }
        if tool == "get_environment" {
            fields["scopedSessionIds"] = json!(narrowed);
        }
    }
    if fields.get("newTab").is_some() && tool != "host_open" {
        return Err("--new-tab requires vault host open".into());
    }
    if let Some(key) = stdin_field {
        if !(tool == "vault_notes_import"
            || (key == "content"
                && matches!(tool.as_str(), "vault_notes_create" | "vault_notes_update")))
        {
            return Err("Unsupported note stdin option for this command".into());
        }
        if ["content", "documents", "attachmentIndex"]
            .iter()
            .any(|k| fields.get(*k).is_some())
        {
            return Err("Cannot combine piped notes with content, documents or attachments".into());
        }
        if tty {
            return Err("Pipe note data to standard input".into());
        }
        let mut bytes = Vec::new();
        input
            .take(4 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "Cannot read piped note")?;
        if bytes.len() > 4 * 1024 * 1024 {
            return Err("Piped note data exceeds 4 MiB".into());
        }
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| "Piped notes must be valid UTF-8")?
            .trim_start_matches('\u{feff}');
        fields[key] = if key == "documents" {
            serde_json::from_str(text).map_err(|_| "Expected a JSON array of documents")?
        } else {
            text.into()
        };
    }
    if tool == "vault_notes_create" && !fields["content"].is_string() {
        return Err("Provide --content or --content-stdin".into());
    }
    if tool == "vault_notes_import" {
        if let Some(raw) = fields.get("attachmentIndex") {
            if fields.get("content").is_some() || fields.get("documents").is_some() {
                return Err("Choose a single note input".into());
            }
            let index = raw
                .as_u64()
                .or_else(|| raw.as_str()?.parse().ok())
                .ok_or("Expected a non-negative attachment index")?;
            fields["attachmentIndex"] = index.into();
            return Ok((tool, fields, output::Output::Json));
        }
        let too_long = |v: &Value| {
            v["content"]
                .as_str()
                .is_some_and(|s| s.encode_utf16().count() > 512_000)
        };
        if let Some(docs) = fields.get("documents") {
            if fields.get("content").is_some() {
                return Err("Choose either content or documents".into());
            }
            if docs
                .as_array()
                .ok_or("Expected a JSON array of documents")?
                .iter()
                .any(too_long)
            {
                return Err("Markdown document exceeds 512,000 characters".into());
            }
        } else if !fields["content"].is_string() || too_long(&fields) {
            return Err("Provide Markdown content up to 512,000 characters".into());
        }
    }
    if tool == "terminal_poll" && !fields["offset"].is_u64() {
        fields["offset"] = 0.into();
    }
    let required = |key: &str| fields[key].as_str().is_some_and(|s| !s.is_empty());
    if (tool.starts_with("sftp_")
        || matches!(
            tool.as_str(),
            "session" | "terminal_execute" | "terminal_start"
        ))
        && !required("sessionId")
    {
        return Err(
            "Missing required --session <id>. Run env --json to inspect available sessions first."
                .into(),
        );
    }
    if matches!(tool.as_str(), "terminal_execute" | "terminal_start") && !required("command") {
        return Err("Missing command after --.".into());
    }
    if matches!(tool.as_str(), "terminal_poll" | "terminal_stop") && !required("jobId") {
        return Err("Missing required --job <id>.".into());
    }
    if tool.starts_with("sftp_") {
        fields.as_object_mut().unwrap().remove("offset");
        let mut rename = |from: &str, to: &str| -> Result<(), String> {
            if let Some(v) = fields.as_object_mut().unwrap().remove(from) {
                if fields.get(to).is_some() {
                    return Err(format!("Conflicting {from} and {to}"));
                }
                fields[to] = v;
            }
            Ok(())
        };
        if !matches!(tool.as_str(), "sftp_upload" | "sftp_download") {
            rename("remotePath", "path")?;
        }
        rename("oldRemotePath", "oldPath")?;
        rename("newRemotePath", "newPath")?;
        let required = |key: &str| fields[key].as_str().is_some_and(|s| !s.is_empty());
        match tool.as_str() {
            "sftp_home" => {}
            "sftp_upload" | "sftp_download" => {
                if !required("remotePath") || !required("localPath") {
                    return Err("Missing required --remote-path and --local-path.".into());
                }
            }
            "sftp_rename" => {
                if !required("oldPath") || !required("newPath") {
                    return Err("Missing required --old-remote-path and --new-remote-path.".into());
                }
            }
            _ if !required("path") => {
                return Err("Missing required --remote-path <remote-path>.".into());
            }
            "sftp_write_file" if !fields["content"].is_string() => {
                return Err("Missing required --content <text> for sftp write.".into());
            }
            "sftp_chmod" if !required("mode") && !fields["mode"].is_u64() => {
                return Err("Missing required --mode for sftp chmod.".into());
            }
            _ => {}
        }
    }
    let format = output::Output::new(&tool, &fields, json);
    if tool.starts_with("sftp_") {
        if let Some(path) = fields["localPath"].as_str() {
            if path.is_empty() {
                return Err("Local path cannot be empty".into());
            }
            fields["localPath"] = std::path::absolute(path)
                .map_err(|_| "Invalid local path")?
                .to_str()
                .ok_or("Invalid local path")?
                .into();
        }
    }
    Ok((tool, fields, format))
}

pub fn run(stdio: bool, args: &[String]) -> Result<(), String> {
    if !stdio && (args.is_empty() || matches!(args[0].as_str(), "capabilities" | "--help" | "help"))
    {
        let status = args
            .windows(2)
            .find(|w| w[0] == "--status")
            .map_or("implemented", |w| w[1].as_str());
        let rows = capabilities()
            .iter()
            .filter(|r| status == "all" || r["status"] == status)
            .collect::<Vec<_>>();
        if args.first().is_some_and(|cmd| cmd == "capabilities")
            && !args.iter().any(|arg| arg == "--json")
        {
            println!("{}", output::commands(&rows));
            return Ok(());
        }
        println!(
            "{}",
            json!({"ok":true,"capabilities":rows,"commands":catalog(),"usage":"netcatty-gpui --tool-cli COMMAND [--args JSON] [--json]","transport":"local-mcp"})
        );
        return Ok(());
    }
    let command = if stdio { None } else { Some(parse(args)?) };
    run_client(command, args)
}

async fn connection(stdio: bool, args: &[String]) -> Result<(u16, String), String> {
    if stdio && !args.is_empty() {
        if let [flag, id] = args {
            if flag == "--client-profile" {
                if std::env::var_os("NETCATTY_MCP_BEARER_TOKEN").is_some()
                    || std::env::var_os("NETCATTY_MCP_PORT").is_some()
                {
                    return Err("Conflicting MCP connection settings".into());
                }
                let endpoint = super::discovery::resolve(id);
                #[cfg(windows)]
                let endpoint = endpoint.await;
                return endpoint.map_err(|_| "Netcatty client profile unavailable".into());
            }
        }
        return Err("Invalid stdio arguments".into());
    }
    let port = std::env::var("NETCATTY_MCP_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .ok_or("Set NETCATTY_MCP_PORT to the local MCP port")?;
    let token = std::env::var("NETCATTY_MCP_BEARER_TOKEN")
        .map_err(|_| "NETCATTY_MCP_BEARER_TOKEN is not set")?;
    Ok((port, token))
}

fn run_client(command: Option<Command>, args: &[String]) -> Result<(), String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(async {
            let (port, token) = connection(command.is_none(), args).await?;
            let mut client = Client::new(port, token)?;
            let profile_args = if cfg!(windows) && command.is_none() {
                args
            } else {
                &[]
            };
            let result = if let Some((name, args, format)) = command {
                client.execute(&name, args).await.and_then(|v| {
                    let rendered = format.render(&name, v);
                    io::stdout()
                        .lock()
                        .write_all(rendered.as_bytes())
                        .map_err(|_| "CLI output unavailable".to_owned())
                })
            } else {
                client
                    .stdio(io::stdin().lock(), io::stdout().lock(), profile_args)
                    .await
            };
            // Never send a stale session DELETE to a recycled port after desktop exit.
            if profile_args.is_empty()
                || connection(true, profile_args)
                    .await
                    .is_ok_and(|(port, token)| client.matches_endpoint(port, &token))
            {
                client.close().await;
            }
            result
        })
}

#[cfg(test)]
#[path = "cli_tests.rs"]
mod tests;
