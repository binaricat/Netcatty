use super::{AiStreamChunk, ToolExecutorFn};
use async_channel::Sender;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};

/// Kept out of tool text, saved exchanges and the replayable output store.
pub struct DesktopFrame {
    pub session: String,
    pub capture: String,
    pub media: String,
    pub bytes: Vec<u8>,
    pub current: Box<dyn Fn() -> bool + Send + Sync>,
}

// The string-only executor also runs unrelated tools. Bind a private return path
// only while polling this desktop call, never keyed by a model-provided id.
tokio::task_local! { static SCREEN: Sender<DesktopFrame>; }

pub fn desktop_frame_sender() -> Option<Sender<DesktopFrame>> {
    SCREEN.try_with(Clone::clone).ok()
}

pub(super) async fn execute(
    exec: &ToolExecutorFn,
    name: &str,
    args: Value,
) -> (Result<String, String>, Option<DesktopFrame>) {
    let (send, receive) = async_channel::bounded(1);
    let target = args["sessionId"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let result = SCREEN
        .scope(send, async { exec(name.to_owned(), args).await })
        .await;
    let frame = receive.try_recv().ok().filter(|frame| {
        let Some(meta) = result
            .as_ref()
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
        else {
            return false;
        };
        meta["ok"] == true
            && meta["sessionId"] == frame.session
            && meta["captureId"] == frame.capture
            && meta["mediaType"] == frame.media
            && matches!(frame.media.as_str(), "image/jpeg" | "image/png")
            && target.as_ref().is_none_or(|id| id == &frame.session)
            && (frame.current)()
    });
    (result, frame)
}

impl DesktopFrame {
    // Outside Auto, approving a key does not approve sharing the resulting pixels.
    pub(super) async fn confirm(&self, tx: &Sender<AiStreamChunk>, model: &str) -> bool {
        let (respond, response) = async_channel::bounded(1);
        let id = uuid::Uuid::new_v4().to_string();
        if tx
            .send(AiStreamChunk::ToolApprovalRequired {
                tool_call_id: id.clone(),
                tool_name: super::permission_grants::SHARE_SCREENSHOT.into(),
                arguments_json:
                    json!({"sessionId":self.session,"model":model,"mediaType":self.media})
                        .to_string(),
                respond,
            })
            .await
            .is_err()
        {
            return false;
        }
        let approved = response.recv().await.unwrap_or(false) && (self.current)();
        let _ = tx
            .send(AiStreamChunk::ToolResult {
                tool_call_id: id,
                output: if approved {
                    "Screenshot approved."
                } else {
                    "Screenshot not shared."
                }
                .into(),
                is_error: !approved,
            })
            .await;
        approved
    }

    fn url(&self) -> String {
        format!(
            "data:{};base64,{}",
            self.media,
            STANDARD.encode(&self.bytes)
        )
    }

    pub(super) fn chat_message(&self) -> Value {
        json!({"role":"user","content":[
            {"type":"text","text":format!("[Captured remote desktop frame: sessionId={}, captureId={}]",self.session,self.capture)},
            {"type":"image_url","image_url":{"url":self.url()}}
        ]})
    }

    pub(super) fn responses(&self, text: &str) -> Value {
        json!([{"type":"input_text","text":text},{"type":"input_image","image_url":self.url()}])
    }

    pub(super) fn anthropic(&self, text: &str) -> Value {
        json!([{"type":"text","text":text},{"type":"image","source":{"type":"base64","media_type":self.media,"data":STANDARD.encode(&self.bytes)}}])
    }

    pub(super) fn gemini(&self) -> Value {
        json!({"inlineData":{"mimeType":self.media,"data":STANDARD.encode(&self.bytes)}})
    }
}

#[cfg(test)]
#[path = "ai_desktop_frame/tests.rs"]
mod tests;
