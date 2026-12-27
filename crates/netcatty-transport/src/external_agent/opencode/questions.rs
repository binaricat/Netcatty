use super::*;
use crate::{ElicitationAction, ElicitationField};

struct Visible<'a>(&'a Sender<AiStreamChunk>, String);
impl Drop for Visible<'_> {
    fn drop(&mut self) {
        let _ = self
            .0
            .try_send(AiStreamChunk::CodebuddyElicitationCompleted(self.1.clone()));
    }
}
fn fields(props: &Value) -> Option<Vec<ElicitationField>> {
    let rows = props["questions"].as_array()?;
    if !(1..=8).contains(&rows.len()) {
        return None;
    }
    let questions=rows.iter().enumerate().map(|(i,q)|json!({
        "id":format!("q{i}"),"question":q["question"],"options":q["options"],"multiSelect":q["multiple"]==true
    })).collect::<Vec<_>>();
    super::super::acp::structured_questions(
        &json!({"inputType":"question","toolCallId":props["id"],"schema":{"questions":questions}}),
    )
}
async fn ask(
    tx: &Sender<AiStreamChunk>,
    fields: Vec<ElicitationField>,
) -> Result<Option<Value>, String> {
    let id = format!("opencode-{}", Uuid::new_v4());
    let (respond, rx) = async_channel::bounded(1);
    tx.send(AiStreamChunk::CodebuddyElicitationRequired {
        elicitation_id: id.clone(),
        source: Some("opencode-native".into()),
        message: None,
        fields: fields.clone(),
        respond,
    })
    .await
    .map_err(|_| CANCELLED)?;
    let _visible = Visible(tx, id);
    let Ok((ElicitationAction::Accept, Some(values))) = rx.recv().await else {
        return Ok(None);
    };
    if values.len() != fields.len() {
        return Ok(None);
    }
    let mut named = serde_json::Map::new();
    for f in &fields {
        let Some(v) = values.get(&f.id).filter(|v| f.accepts_answer(v)) else {
            return Ok(None);
        };
        // Protect by original question title, not synthetic field id. This
        // allows the privacy policy to recognise e.g. a password field.
        let row = if f.options.is_empty() {
            let text = v.as_str().unwrap_or_default().trim();
            if text.is_empty() || text.encode_utf16().count() > 2000 {
                return Ok(None);
            }
            json!([text])
        } else if v.is_array() {
            v.clone()
        } else {
            json!([v])
        };
        named.insert(f.title.clone(), row);
    }
    let protected = crate::ai_model_privacy::external::protect_answer(Value::Object(named)).await?;
    let answers = fields
        .iter()
        .map(|f| protected[&f.title].clone())
        .collect::<Vec<_>>();
    if answers.iter().any(|row| !row.is_array()) {
        return Err(INVALID.into());
    }
    Ok(Some(json!({"answers":answers})))
}

pub(super) async fn handle(
    api: &Api,
    props: Value,
    permission: bool,
    allow_bash: bool,
    events: Option<&Sender<AiStreamChunk>>,
) -> Result<(), String> {
    let id = props["id"].as_str().ok_or(INVALID)?;
    let result = if permission {
        let mut approved = false;
        if let Some(tx) = events.filter(|_| allow_bash && props["permission"] == "bash") {
            let (respond, rx) = async_channel::bounded(1);
            tx.send(AiStreamChunk::ToolApprovalRequired {
                tool_call_id: format!("opencode-permission-{}", Uuid::new_v4()),
                tool_name: "bash".into(),
                arguments_json: json!({"patterns":props["patterns"],"metadata":props["metadata"]})
                    .to_string(),
                respond,
            })
            .await
            .map_err(|_| CANCELLED)?;
            approved = rx.recv().await.unwrap_or(false);
        }
        api.post(
            &["permission", id, "reply"],
            Some(json!({"reply":if approved{"once"}else{"reject"}})),
        )
        .await?
    } else {
        let answer = match (events, fields(&props)) {
            (Some(tx), Some(fields)) => ask(tx, fields).await?,
            _ => None,
        };
        api.post(
            &[
                "question",
                id,
                if answer.is_some() { "reply" } else { "reject" },
            ],
            answer,
        )
        .await?
    };
    if result != true {
        return Err("OpenCode did not accept a response".into());
    }
    Ok(())
}
