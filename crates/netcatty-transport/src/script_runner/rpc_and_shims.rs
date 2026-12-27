use super::*;

pub(super) async fn handle_script_rpc(
    method: &str,
    params: &Value,
    transport: &Arc<dyn TerminalTransport>,
    output_buffer: &Arc<ScriptOutputBuffer>,
    shared: &Arc<ScriptRunShared>,
) -> Result<Value, TransportError> {
    // Enforce at the actual operation boundary, regardless of the JS call syntax.
    if shared.observer && matches!(method,
        "terminal.send" | "terminal.sendLine" | "terminal.sendCtrlC" | "screen.clear"
        | "terminal.clearBuffer" | "session.startLog" | "session.disconnect")
    {
        return Err(TransportError::Protocol(format!("Observer mode: {method} is disabled. Switch to Confirm or Auto mode.")));
    }
    match method {
        "progress.start" | "progress.set" | "progress.step" | "progress.done" => {
            shared.activity.lock().update_progress(method, params);
            shared.publish();
            Ok(Value::Null)
        }
        "dialog.alert" => {
            let message = params["message"].as_str().unwrap_or_default().to_string();
            dispatch_script_dialog(shared, ScriptDialogKind::Alert, message).await
        }
        "dialog.confirm" => {
            let message = params["message"].as_str().unwrap_or_default().to_string();
            let val = dispatch_script_dialog(shared, ScriptDialogKind::Confirm, message).await?;
            Ok(Value::Bool(val.as_bool().unwrap_or(false)))
        }
        "dialog.prompt" => {
            let message = params["message"].as_str().unwrap_or_default().to_string();
            let default_value = params["defaultValue"].as_str().unwrap_or_default().to_string();
            let sensitive = params["sensitive"].as_bool().unwrap_or(false);
            let val = dispatch_script_dialog(
                shared,
                ScriptDialogKind::Prompt {
                    default_value,
                    sensitive,
                },
                message,
            )
            .await?;
            Ok(Value::String(
                val.as_str().map(ToString::to_string).unwrap_or_default(),
            ))
        }
        "dialog.form" | "dialog.select" | "dialog.radio" | "dialog.checkbox" => {
            let message = params["message"].as_str().unwrap_or_default().to_owned();
            let single = method != "dialog.form";
            let raw = if single {
                json!([{
                    "type": method.trim_start_matches("dialog."),
                    "name": "value",
                    "label": message,
                    "options": params["options"],
                    "defaultValue": params.get("defaultChecked").unwrap_or(&params["defaultValue"]),
                }])
            } else {
                params["fields"].clone()
            };
            let fields = netcatty_domain::script_form::parse_fields(&raw)
                .map_err(TransportError::Protocol)?;
            let label = |key: &str| params[key].as_str().unwrap_or_default().to_owned();
            let labels = FormLabels {
                title: label("title"),
                submit: label("submitLabel"),
                cancel: label("cancelLabel"),
            };
            let value = dispatch_script_dialog(shared, ScriptDialogKind::Form { fields, labels }, message).await?;
            if single {
                Ok(value.get("value").cloned().unwrap_or(value))
            } else {
                Ok(value)
            }
        }
        "dialog.waitForTimeout" => {
            let pattern = params["pattern"].as_str().unwrap_or_default().to_string();
            let timeout_ms = params["timeoutMs"]
                .as_u64()
                .unwrap_or(DEFAULT_WAIT_TIMEOUT_MS);
            let message = params["message"]
                .as_str()
                .map(ToString::to_string)
                .unwrap_or_else(|| {
                    format!("Timed out waiting for \"{pattern}\" after {timeout_ms}ms")
                });
            let val = dispatch_script_dialog(
                shared,
                ScriptDialogKind::WaitForTimeout {
                    pattern,
                    timeout_ms,
                },
                message,
            )
            .await?;
            Ok(Value::String(
                val.as_str().unwrap_or("abort").to_string(),
            ))
        }
        "session.isConnected" => Ok(Value::Bool(!output_buffer.is_closed())),
        "session.getMeta" => {
            let connected = !output_buffer.is_closed();
            Ok(json!({
                "connected": connected,
                "name": if connected { shared.host.label.as_str() } else { "" },
                "hostname": if connected { shared.host.hostname.as_str() } else { "" },
                "username": if connected { shared.host.username.as_str() } else { "" },
            }))
        }
        "session.startLog" => {
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            shared.push_log("step", "startLog");
            let start = shared.hooks.start_session_log.as_ref()
                .ok_or_else(|| TransportError::Unsupported("Session logging unavailable".into()))?;
            if shared.log_token.lock().is_some() {
                return Err(TransportError::Io("Session log is already active".into()));
            }
            let token = start(&shared.session_id, path).map_err(TransportError::Io)?;
            *shared.log_token.lock() = Some(token);
            Ok(json!(true))
        }
        "session.stopLog" => {
            shared.push_log("step", "stopLog");
            shared.stop_owned_log().map_err(TransportError::Io)?;
            Ok(json!(true))
        }
        "session.disconnect" => {
            shared.push_log("step", "disconnect");
            if let Some(cb) = &shared.hooks.disconnect_session {
                cb(&shared.session_id).map_err(TransportError::Io)?;
            } else {
                let _ = transport.close().await;
            }
            output_buffer.origin.as_ref().unwrap_or(output_buffer).mark_closed();
            Ok(json!(true))
        }
        "terminal.send" => {
            let text = params
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("");
            let sensitive = params
                .get("sensitive")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if sensitive {
                if let Some(cb) = &shared.hooks.on_sensitive_write {
                    cb(&shared.session_id, text);
                }
            }
            let visible = if sensitive {
                "[sensitive]".to_owned()
            } else {
                text.replace('\r', "\\r").replace('\n', "\\n")
                    .replace('\x03', "^C").replace('\x1b', "\\e")
            };
            shared.push_log("step", format!("→ {visible}"));
            if !text.is_empty() && text != "\x03" {
                output_buffer.begin_line();
                output_buffer.consume_before_line();
            }
            transport.write(Bytes::from(text.to_string())).await?;
            Ok(json!(true))
        }
        "terminal.sendLine" => {
            let text = params
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("");
            let sensitive = params
                .get("sensitive")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !sensitive {
                shared.push_log("step", format!("→ {text}"));
            } else {
                shared.push_log("step", "→ [sensitive]");
                if let Some(cb) = &shared.hooks.on_sensitive_write {
                    cb(&shared.session_id, text);
                }
            }
            // Mark prompt floor before sending body so any prompt arriving during
            // the 30ms bastion split stays waitable for the next step (#1960).
            output_buffer.begin_line();
            if !text.is_empty() {
                transport.write(Bytes::from(text.to_string())).await?;
                tokio::select! {
                    _ = shared.cancel.cancelled() => return Err(TransportError::Cancelled),
                    _ = tokio::time::sleep(Duration::from_millis(30)) => {}
                }
            }
            transport.write(Bytes::from_static(b"\r")).await?;
            output_buffer.consume_before_line();
            Ok(json!(true))
        }
        "terminal.sendCtrlC" => {
            shared.push_log("step", "^C");
            transport.interrupt().await?;
            Ok(json!(true))
        }
        "terminal.waitFor" | "terminal.waitForText" | "terminal.waitForRegex" => {
            let pattern = params
                .get("pattern")
                .and_then(Value::as_str)
                .ok_or_else(|| TransportError::Protocol("waitFor requires pattern".into()))?;
            let is_regex = params
                .get("regex")
                .and_then(Value::as_bool)
                .unwrap_or(method == "terminal.waitForRegex");
            let timeout_ms = params
                .get("timeoutMs")
                .and_then(Value::as_u64)
                .unwrap_or(DEFAULT_WAIT_TIMEOUT_MS);
            loop {
                match output_buffer
                    .wait_for(
                        pattern,
                        is_regex,
                        Duration::from_millis(timeout_ms),
                        &shared.cancel,
                    )
                    .await
                {
                    Ok(matched) => return Ok(json!(matched)),
                    Err(TransportError::Timeout(_)) if shared.dialogs.is_some() => {
                        let action = dispatch_script_dialog(
                            shared,
                            ScriptDialogKind::WaitForTimeout {
                                pattern: pattern.to_string(),
                                timeout_ms,
                            },
                            format!(
                                "Timed out waiting for \"{pattern}\" after {timeout_ms}ms"
                            ),
                        )
                        .await?;
                        match action.as_str().unwrap_or("abort") {
                            "retry" => continue,
                            "continue" | "skip" => return Ok(Value::String(String::new())),
                            _ => return Err(TransportError::Cancelled),
                        }
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        "terminal.waitForAny" => {
            let raw_patterns = params
                .get("patterns")
                .and_then(Value::as_array)
                .ok_or_else(|| TransportError::Protocol("waitForAny requires patterns array".into()))?;
            let mut parsed = Vec::with_capacity(raw_patterns.len());
            for item in raw_patterns {
                if let Some(s) = item.as_str() {
                    parsed.push((s.to_string(), false));
                } else if let Some(obj) = item.as_object() {
                    let pat = obj
                        .get("pattern")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let is_regex = obj.get("regex").and_then(Value::as_bool).unwrap_or(false);
                    parsed.push((pat, is_regex));
                }
            }
            let label = parsed
                .iter()
                .map(|(p, _)| p.as_str())
                .collect::<Vec<_>>()
                .join(" | ");
            let timeout_ms = params
                .get("timeoutMs")
                .and_then(Value::as_u64)
                .unwrap_or(DEFAULT_WAIT_TIMEOUT_MS);
            loop {
                match output_buffer
                    .wait_for_any(&parsed, Duration::from_millis(timeout_ms), &shared.cancel)
                    .await
                {
                    Ok(idx) => return Ok(json!(idx)),
                    Err(TransportError::Timeout(_)) if shared.dialogs.is_some() => {
                        let action = dispatch_script_dialog(
                            shared,
                            ScriptDialogKind::WaitForTimeout {
                                pattern: label.clone(),
                                timeout_ms,
                            },
                            format!("Timed out waiting for \"{label}\" after {timeout_ms}ms"),
                        )
                        .await?;
                        match action.as_str().unwrap_or("abort") {
                            "retry" => continue,
                            "continue" | "skip" => return Ok(json!(-1)),
                            _ => return Err(TransportError::Cancelled),
                        }
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        "terminal.waitForPrompt" => {
            let timeout_ms = params
                .get("timeoutMs")
                .and_then(Value::as_u64)
                .unwrap_or(DEFAULT_PROMPT_TIMEOUT_MS);
            let step = shared.activity.lock().operations;
            loop {
                match output_buffer
                    .wait_for_session_prompt(
                        Duration::from_millis(timeout_ms),
                        &shared.cancel,
                        shared.host.protocol == "local",
                    )
                    .await
                {
                    Ok(prompt) => return Ok(json!(prompt)),
                    Err(TransportError::Timeout(_)) if shared.dialogs.is_some() => {}
                    Err(error) => return Err(prompt_wait_error(error, step)),
                }
                let answer = dispatch_script_dialog(
                    shared,
                    ScriptDialogKind::WaitForTimeout { pattern: "shell prompt".into(), timeout_ms },
                    format!("Timed out waiting for the shell prompt after {timeout_ms}ms"),
                )
                .await?;
                if shared.cancel.is_cancelled() || output_buffer.is_closed() {
                    return Err(TransportError::Cancelled);
                }
                match answer.as_str() {
                    Some("retry") => continue,
                    Some("skip" | "continue") => return Ok(json!(-1)),
                    _ => return Err(TransportError::Cancelled),
                }
            }
        }
        "terminal.readOutput" => {
            let max_bytes = params
                .get("maxBytes")
                .and_then(Value::as_u64)
                .unwrap_or(65_536) as usize;
            Ok(json!(output_buffer.read_tail(max_bytes)))
        }
        "screen.getSnapshot" => {
            let snap = shared
                .hooks
                .get_screen_snapshot
                .as_ref()
                .and_then(|f| f(&shared.session_id))
                .unwrap_or_else(|| {
                    let raw = output_buffer.read_tail(0);
                    let lines: Vec<String> = if raw.is_empty() {
                        Vec::new()
                    } else {
                        raw.lines().map(ToString::to_string).collect()
                    };
                    let current_row = lines.len().saturating_sub(1).min(u16::MAX as usize) as u16;
                    ScriptScreenSnapshot {
                        lines,
                        rows: 24,
                        cols: 80,
                        current_row,
                    }
                });
            Ok(serde_json::to_value(snap).unwrap_or_else(|_| json!({
                "lines": [],
                "rows": 24,
                "cols": 80,
                "currentRow": 0,
            })))
        }
        "screen.getText" => {
            let start_row = params
                .get("startRow")
                .and_then(Value::as_u64)
                .map(|v| v as usize);
            let end_row = params
                .get("endRow")
                .and_then(Value::as_u64)
                .map(|v| v as usize);
            let snap = shared
                .hooks
                .get_screen_snapshot
                .as_ref()
                .and_then(|f| f(&shared.session_id));
            let (text, rows, cols, current_row) = if let Some(snap) = snap {
                let text = if snap.lines.is_empty() {
                    output_buffer.read_tail(0)
                } else {
                    let len = snap.lines.len();
                    let start = start_row.unwrap_or(0).min(len);
                    let end = end_row
                        .map(|e| e.saturating_add(1).min(len))
                        .unwrap_or(len);
                    if start >= end {
                        String::new()
                    } else {
                        snap.lines[start..end].join("\n")
                    }
                };
                (text, snap.rows, snap.cols, snap.current_row)
            } else {
                let raw = output_buffer.read_tail(0);
                let lines: Vec<&str> = if raw.is_empty() {
                    Vec::new()
                } else {
                    raw.lines().collect()
                };
                let text = if lines.is_empty() {
                    raw.clone()
                } else if start_row.is_some() || end_row.is_some() {
                    let len = lines.len();
                    let start = start_row.unwrap_or(0).min(len);
                    let end = end_row
                        .map(|e| e.saturating_add(1).min(len))
                        .unwrap_or(len);
                    if start >= end {
                        String::new()
                    } else {
                        lines[start..end].join("\n")
                    }
                } else {
                    raw.clone()
                };
                let current_row = lines.len().saturating_sub(1).min(u16::MAX as usize) as u16;
                (text, 24, 80, current_row)
            };
            Ok(json!({
                "text": text,
                "rows": rows,
                "cols": cols,
                "currentRow": current_row,
            }))
        }
        "screen.clear" => {
            shared.push_log("step", "clear");
            output_buffer.begin_line();
            output_buffer.consume_before_line();
            transport.write(Bytes::from_static(b"\x1b[2J\x1b[H")).await?;
            Ok(json!(true))
        }
        "terminal.clearBuffer" => {
            output_buffer.clear();
            Ok(json!(true))
        }
        "sleep" => {
            let ms = params.get("ms").and_then(Value::as_u64).unwrap_or(0);
            tokio::select! {
                _ = shared.cancel.cancelled() => return Err(TransportError::Cancelled),
                _ = tokio::time::sleep(Duration::from_millis(ms)) => {}
            }
            Ok(json!(true))
        }
        "log" => {
            let level = params
                .get("level")
                .and_then(Value::as_str)
                .unwrap_or("info");
            let msg = params
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("");
            shared.push_log(level, msg);
            Ok(json!(true))
        }
        "notify" => {
            let title = params
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("Netcatty Script");
            let body = params
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or("");
            shared.push_notification(title, body);
            shared.push_log("info", format!("[notify] {title}: {body}"));
            Ok(json!(true))
        }
        other => Err(TransportError::Unsupported(format!(
            "unknown script RPC method '{other}'"
        ))),
    }
}
