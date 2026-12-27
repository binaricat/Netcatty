//! Interactive questions never pass through the automatic tool-approval path.
use super::*;
use crate::{ElicitationAction, ElicitationField};
use serde_json::Map;
use std::sync::atomic::{AtomicU64, Ordering};

mod schema;

pub(super) fn structured_questions(params: &Value) -> Option<Vec<ElicitationField>> {
    schema::native(params)
}

type Answer = (ElicitationAction, Option<Map<String, Value>>);

#[derive(Clone, Copy)]
pub(super) struct Support {
    native: bool,
    grok: bool,
    forms: bool,
    kind: ExternalAgentKind,
}

impl Support {
    pub(super) fn new(kind: ExternalAgentKind, enabled: bool, ui: bool) -> Self {
        Self {
            native: ui && enabled && kind == ExternalAgentKind::CodeBuddy,
            grok: ui && kind == ExternalAgentKind::Grok,
            forms: ui
                && (kind == ExternalAgentKind::CodeBuddy
                    || (kind == ExternalAgentKind::OpenCode && enabled)),
            kind,
        }
    }

    pub(super) fn capabilities(self) -> Value {
        let mut caps = json!({});
        if self.native {
            caps["_meta"] = json!({"codebuddy.ai":{"question":true}});
        }
        if self.forms {
            // ACP declares an object here. The SDK stream-json flag is a separate protocol.
            caps["elicitation"] = json!({"form":{}});
        }
        caps
    }
}

pub(super) struct Pending {
    grok: bool,
    rpc_id: Value,
    ui_id: String,
    protocol_id: Option<String>,
    native: bool,
    fields: Vec<ElicitationField>,
    deadline: tokio::time::Instant,
    rx: async_channel::Receiver<Answer>,
}

impl Pending {
    pub(super) fn complete(&self, params: &Value, session: Option<&str>) -> bool {
        !self.native
            && self.protocol_id.is_some()
            && params["elicitationId"].as_str() == self.protocol_id.as_deref()
            && (params.get("sessionId").is_none() || session_id(params) == session)
    }

    pub(super) async fn expired(&self) {
        tokio::time::sleep_until(self.deadline).await;
    }

    pub(super) async fn answer(&self) -> Answer {
        self.rx
            .recv()
            .await
            .unwrap_or((ElicitationAction::Cancel, None))
    }

    pub(super) async fn withdraw(&self, client: &Client<'_>) -> Result<(), String> {
        client
            .emit(AiStreamChunk::CodebuddyElicitationCompleted(
                self.ui_id.clone(),
            ))
            .await
    }

    pub(super) async fn response(&self, (action, content): Answer) -> Result<Value, String> {
        let result = match (action, content) {
            (ElicitationAction::Accept, Some(map)) if schema::valid(&self.fields, &map) => {
                use crate::ai_model_privacy::external;
                let sensitive: Vec<_> = self
                    .fields
                    .iter()
                    .filter(|f| f.options.is_empty() && external::credential(&f.title))
                    .map(|f| f.id.clone())
                    .collect();
                let map = external::protect_fields(Value::Object(map), &sensitive).await?;
                if self.grok {
                    grok_response(&self.fields, &map)
                } else if self.native {
                    json!({"outcome":"submitted","answers":map})
                } else {
                    json!({"action":"accept","content":map})
                }
            }
            (ElicitationAction::Decline, _) if !self.native => json!({"action":"decline"}),
            _ => declined(self.native),
        };
        Ok(json!({"jsonrpc":"2.0","id":self.rpc_id,"result":result}))
    }
}

fn declined(native: bool) -> Value {
    if native {
        json!({"outcome":"cancelled"})
    } else {
        json!({"action":"cancel"})
    }
}

impl Client<'_> {
    pub(super) async fn begin_question(
        &mut self,
        pending: &mut Option<Pending>,
        current: bool,
        message: &Value,
    ) -> Result<(), String> {
        let grok = message["method"] == "_x.ai/ask_user_question";
        let native = grok || message["method"] == "_codebuddy.ai/question";
        let params = &message["params"];
        let rpc_id = message["id"].clone();
        let allowed = if grok {
            self.questions.grok
        } else if native {
            self.questions.native
        } else {
            self.questions.forms
        };
        let eligible = current
            && allowed
            && pending.is_none()
            && self.session.is_some()
            && session_id(params) == self.session.as_deref();
        let parsed = eligible
            .then(|| {
                if grok {
                    grok_questions(params)
                } else if native {
                    structured_questions(params)
                } else {
                    schema::form(params)
                }
            })
            .flatten();
        let Some(fields) = parsed else {
            return self
                .write(json!({"jsonrpc":"2.0","id":rpc_id,"result":declined(native)}))
                .await;
        };
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let ui_id = format!("acp-form-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        let protocol_id = params["_meta"]["codebuddy.ai"]["elicitationId"]
            .as_str()
            .or_else(|| params["elicitationId"].as_str())
            .filter(|v| !v.is_empty())
            .map(str::to_owned);
        let (respond, rx) = async_channel::bounded(1);
        let source = match (self.questions.kind, native) {
            (ExternalAgentKind::Grok, _) => "grok",
            (ExternalAgentKind::OpenCode, _) => "opencode-native",
            (_, true) => "codebuddy-native",
            _ => "codebuddy",
        };
        self.emit(AiStreamChunk::CodebuddyElicitationRequired {
            elicitation_id: ui_id.clone(),
            source: Some(source.into()),
            message: params["message"].as_str().map(str::to_owned),
            fields: fields.clone(),
            respond,
        })
        .await?;
        *pending = Some(Pending {
            grok,
            rpc_id,
            ui_id,
            protocol_id,
            native,
            fields,
            deadline: tokio::time::Instant::now() + Duration::from_secs(110),
            rx,
        });
        Ok(())
    }
}

#[cfg(test)]
mod schema_tests;

// Grok sends ordered questions without IDs. Assign local keys before applying
// the shared bounds, duplicate checks and option validation.
fn grok_questions(params: &Value) -> Option<Vec<ElicitationField>> {
    let rows = params["questions"].as_array()?;
    if !(1..=8).contains(&rows.len()) {
        return None;
    }
    let mut rows = rows.clone();
    for (i, row) in rows.iter_mut().enumerate() {
        row.as_object_mut()?
            .insert("id".into(), json!(format!("q{i}")));
    }
    structured_questions(
        &json!({"inputType":"question", "toolCallId":params["toolCallId"], "schema":{"questions":rows}}),
    )
}

fn grok_response(fields: &[ElicitationField], map: &Value) -> Value {
    let mut answers = Map::new();
    let mut notes = Map::new();
    for f in fields {
        let v = &map[&f.id];
        let selected = if f.options.is_empty() {
            let Some(text) = v.as_str().map(str::trim).filter(|t| !t.is_empty()) else {
                return declined(true);
            };
            notes.insert(f.title.clone(), json!({"notes":text}));
            json!(["Other"])
        } else if v.is_array() {
            v.clone()
        } else {
            json!([v])
        };
        answers.insert(f.title.clone(), selected);
    }
    let mut result = json!({"outcome":"accepted","answers":answers});
    if !notes.is_empty() {
        result["annotations"] = Value::Object(notes);
    }
    result
}

impl Client<'_> {
    // Plan approval is a separate one-shot decision, even in Auto.
    pub(super) async fn grok_plan(&self, current: bool, params: &Value) -> bool {
        if !current
            || !self.questions.grok
            || self.permission_mode == AiPermissionMode::Observer
            || self.session.is_none()
            || session_id(params) != self.session.as_deref()
        {
            return false;
        }
        let Some(id) = params["toolCallId"]
            .as_str()
            .filter(|id| !id.trim().is_empty() && id.len() <= 512)
        else {
            return false;
        };
        let Some(plan) = params["planContent"]
            .as_str()
            .filter(|p| !p.trim().is_empty() && p.len() <= 128 * 1024)
        else {
            return false;
        };
        let (respond, rx) = async_channel::bounded(1);
        if self
            .emit(AiStreamChunk::ToolApprovalRequired {
                tool_call_id: id.into(),
                tool_name: "Grok plan review".into(),
                arguments_json: json!({"interactionKind":"plan-review","plan":plan}).to_string(),
                respond,
            })
            .await
            .is_err()
        {
            return false;
        }
        tokio::select! {
            biased;
            _=self.cancel.cancelled()=>false,
            result=timeout(Duration::from_secs(110), rx.recv())=>matches!(result,Ok(Ok(true))),
        }
    }
}
