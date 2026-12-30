//! One isolated test process, one irreversible budget. No fallback to normal retries.
use crate::types::TransportError;
use reqwest::{Client, Response, header::HeaderMap};
use serde_json::Value;
use std::sync::{Mutex, OnceLock};

const URL: &str = "https://ollama.com/v1/chat/completions";
pub const MODEL: &str = "deepseek-v4.1-flash:1214";
pub const PROMPT: &str =
    "Reply with only the filename from the attachment placeholder. Do not use tools.";
pub const FILES: [&str; 2] = ["A-cedar-517.txt", "B-linen-826.txt"];
pub(super) static GATE: OnceLock<Gate> = OnceLock::new();

#[derive(Default)]
struct Budget {
    used: usize,
    validated: usize,
    armed: bool,
}

impl Budget {
    fn reserve(&mut self, url: &str) -> Option<usize> {
        if !std::mem::take(&mut self.armed) || self.used >= 2 || url != URL {
            return None;
        }
        self.used += 1;
        Some(self.used - 1)
    }
}

pub struct Gate {
    budget: Mutex<Budget>,
    live: bool,
}

pub fn install(live: bool) -> &'static Gate {
    let mut check = Budget::default();
    for bad in [
        "http://ollama.com/v1/chat/completions",
        "https://ollama.com:444/v1/chat/completions",
        "https://ollama.com.evil.invalid/v1/chat/completions",
        "https://ollama.com/api/tags",
        "https://ollama.com/v1/chat/completions?x",
        "https://ollama.com@invalid.test/v1/chat/completions",
    ] {
        check.armed = true;
        assert!(check.reserve(bad).is_none());
    }
    for expected in [Some(0), Some(1), None] {
        check.armed = true;
        assert_eq!(check.reserve(URL), expected);
        assert!(check.reserve(URL).is_none());
    }
    assert!(
        GATE.set(Gate {
            budget: Mutex::default(),
            live
        })
        .is_ok()
    );
    GATE.get().unwrap()
}

impl Gate {
    pub fn verify(&self, turn: usize) {
        assert_eq!(self.budget.lock().unwrap().validated, turn + 1);
    }

    pub fn arm(&self, turn: usize) {
        let mut budget = self.budget.lock().unwrap();
        assert_eq!(budget.used, turn);
        assert!(!budget.armed && turn < 2);
        budget.armed = true;
    }

    pub(super) async fn post(
        &self,
        url: &str,
        headers: &HeaderMap,
        body: &Value,
    ) -> Result<Response, TransportError> {
        let denied = || TransportError::Protocol("Restricted test request stopped".into());
        let turn = self
            .budget
            .lock()
            .unwrap()
            .reserve(url)
            .ok_or_else(denied)?;
        let client = Client::builder()
            .no_proxy()
            .https_only(true)
            .http1_only()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(std::time::Duration::from_secs(45))
            .build()
            .map_err(|_| denied())?;
        // Only send the synthetic attachment test. Never include the desktop
        // system context, local paths, tools, or extra provider metadata.
        let messages = body["messages"]
            .as_array()
            .filter(|m| m.len() == 2)
            .ok_or_else(denied)?;
        if messages[0]["role"] != "system" || !body["tools"].is_null() {
            return Err(denied());
        }
        let body = serde_json::json!({
            "model":body["model"], "stream":body["stream"], "max_tokens":512,
            "messages":[{"role":"system","content":"Return the exact filename only."},messages[1]]
        });
        let request = client
            .post(url)
            .headers(headers.clone())
            .json(&body)
            .build()
            .map_err(|_| denied())?;
        let bytes = request
            .body()
            .and_then(|b| b.as_bytes())
            .ok_or_else(denied)?;
        let wire: Value = serde_json::from_slice(bytes).map_err(|_| denied())?;
        let messages = wire["messages"].as_array().ok_or_else(denied)?;
        let user = messages.last().ok_or_else(denied)?;
        let parts = user["content"].as_array().ok_or_else(denied)?;
        let placeholder = format!(
            "[file attachment omitted to keep the AI request small: filename={}, mediaType=text/plain, 8 chars]",
            FILES[turn]
        );
        if request.url().as_str() != URL
            || request.headers().contains_key("host")
            || wire["model"] != MODEL
            || wire["stream"] != true
            || !wire["tools"].is_null()
            || messages.len() != 2
            || messages[0]["role"] != "system"
            || user["role"] != "user"
            || parts.len() != 2
            || parts[0]["text"] != PROMPT
            || parts[1]["text"] != placeholder
            || user
                != &serde_json::json!({"role":"user","content":[{"type":"text","text":PROMPT},{"type":"text","text":placeholder}]})
            || bytes
                .windows(FILES[1 - turn].len())
                .any(|s| s == FILES[1 - turn].as_bytes())
        {
            return Err(denied());
        }
        self.budget.lock().unwrap().validated += 1;
        eprintln!(
            "turn={} marker={} foreign=false live={}",
            turn + 1,
            FILES[turn],
            self.live
        );
        if !self.live {
            return Err(denied());
        }
        let response = client.execute(request).await.map_err(|_| denied())?;
        eprintln!(
            "turn={} model_http_status={}",
            turn + 1,
            response.status().as_u16()
        );
        if !response.status().is_success() {
            return Err(denied());
        }
        Ok(response)
    }
}
