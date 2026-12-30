//! Presentation of operations actually dispatched by this script.
use serde_json::Value;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct ScriptActivity {
    pub operations: usize,
    pub label: String,
    pub waiting_for: Option<String>,
    pub last_sent: Option<String>,
    pub progress: Option<ScriptProgress>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptProgress {
    pub label: String,
    pub current: f64,
    pub total: f64,
}

fn shortened(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    text.chars()
        .take(limit - 1)
        .chain(std::iter::once('…'))
        .collect()
}

impl ScriptActivity {
    pub(super) fn begin(&mut self, method: &str, params: &Value) -> bool {
        let label = match method {
            "terminal.send" | "terminal.sendLine" | "terminal.sendCtrlC" => {
                let text = if params["sensitive"] == true {
                    "[sensitive]".into()
                } else if method == "terminal.sendCtrlC" {
                    "^C".into()
                } else {
                    params["text"]
                        .as_str()
                        .unwrap_or_default()
                        .replace('\r', "\\r")
                        .replace('\n', "\\n")
                        .replace('\x03', "^C")
                        .replace('\x1b', "\\e")
                };
                let label = format!(
                    "{}: {}",
                    if method == "terminal.sendLine" {
                        "sendLine"
                    } else {
                        "send"
                    },
                    shortened(&text, 60)
                );
                self.last_sent = Some(text);
                label
            }
            "terminal.waitForAny" => {
                let pattern = params["patterns"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|item| item["pattern"].as_str().or_else(|| item.as_str()))
                    .collect::<Vec<_>>()
                    .join(" | ");
                let label = format!("waitForAny {}", shortened(&pattern, 60));
                self.waiting_for = Some(pattern);
                label
            }
            "session.startLog" => "startLog".into(),
            "session.disconnect" => "disconnect".into(),
            "screen.clear" => "clear".into(),
            "terminal.waitFor"
            | "terminal.waitForText"
            | "terminal.waitForRegex"
            | "terminal.waitForPrompt" => {
                let prompt = method == "terminal.waitForPrompt";
                let pattern = if prompt {
                    "shell prompt"
                } else {
                    params["pattern"].as_str().unwrap_or_default()
                };
                self.waiting_for = Some(pattern.into());
                if prompt {
                    "waitForPrompt".into()
                } else {
                    let operation = method.trim_start_matches("terminal.");
                    format!("{operation} {}", shortened(pattern, 60))
                }
            }
            "sleep" => format!("sleep {}ms", params["ms"].as_u64().unwrap_or_default()),
            "terminal.clearBuffer" => "clear".into(),
            "log" => "log".into(),
            _ => return false,
        };
        self.operations += 1;
        self.label = shortened(&label, 80);
        true
    }

    pub(super) fn update_progress(&mut self, method: &str, params: &Value) {
        if method == "progress.start" {
            let label = shortened(
                params["label"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Progress"),
                60,
            );
            self.label = label.clone();
            self.progress = Some(ScriptProgress {
                label,
                current: 0.,
                total: params["total"].as_f64().unwrap_or(1.).max(1.),
            });
        } else if let Some(progress) = &mut self.progress {
            match method {
                "progress.done" => {
                    self.progress = None;
                    return;
                }
                "progress.step" => progress.current = (progress.current + 1.).min(progress.total),
                "progress.set" => {
                    progress.current = params["current"]
                        .as_f64()
                        .unwrap_or_default()
                        .clamp(0., progress.total)
                }
                _ => return,
            }
            if let Some(detail) = params["detail"].as_str().filter(|s| !s.is_empty()) {
                self.label = shortened(detail, 80);
            }
        }
    }
}
