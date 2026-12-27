//! Shared external-agent `AgentActivity` normalizers (`06c-067`, `06a-005`).
//! Maps Codex SDK / App Server, Claude Code, and ACP native events into
//! `netcatty_domain::agent_activity::AgentActivity`.

use netcatty_domain::agent_activity::{
    ActivityDetail, ActivityStatus, AgentActivity, FileChange, FileChangeKind, PlanItem,
};
use serde_json::Value;

pub fn parse_file_changes(raw: &Value) -> Vec<FileChange> {
    let Some(arr) = raw.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|entry| {
            let path = entry["path"]
                .as_str()
                .or_else(|| entry["file_path"].as_str())
                .or_else(|| entry["filePath"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())?
                .to_owned();
            let kind = match entry["kind"]
                .as_str()
                .or_else(|| entry["type"].as_str())
                .unwrap_or("update")
                .to_ascii_lowercase()
                .as_str()
            {
                "add" | "create" | "created" | "new" => FileChangeKind::Add,
                "delete" | "remove" | "deleted" => FileChangeKind::Delete,
                _ => FileChangeKind::Update,
            };
            Some(FileChange { path, kind })
        })
        .collect()
}

pub fn parse_plan_items(raw: &Value) -> Vec<PlanItem> {
    let Some(arr) = raw.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|entry| {
            let text = entry["text"]
                .as_str()
                .or_else(|| entry["content"].as_str())
                .or_else(|| entry["step"].as_str())
                .or_else(|| entry["title"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())?
                .to_owned();
            let completed = entry["completed"].as_bool().unwrap_or_else(|| {
                matches!(
                    entry["status"].as_str().unwrap_or_default(),
                    "completed" | "done"
                )
            });
            Some(PlanItem { text, completed })
        })
        .collect()
}

pub fn codex_item_activity(item: &Value, completed: bool) -> Option<AgentActivity> {
    let id = item["id"].as_str().filter(|s| !s.is_empty())?.to_owned();
    let failed = item["status"] == "failed"
        || !item["error"].is_null()
        || item["exit_code"].as_i64().is_some_and(|v| v != 0);
    let status = if failed {
        ActivityStatus::Failed
    } else if completed || item["status"] == "completed" {
        ActivityStatus::Completed
    } else {
        ActivityStatus::Running
    };
    let detail = match item["type"].as_str()? {
        "file_change" | "fileChange" => ActivityDetail::FileChange {
            status,
            changes: parse_file_changes(&item["changes"]),
        },
        "web_search" | "webSearch" => ActivityDetail::WebSearch {
            status,
            query: item["query"]
                .as_str()
                .or_else(|| item["input"]["query"].as_str())
                .unwrap_or_default()
                .to_owned(),
        },
        "todo_list" | "todoList" | "plan" => ActivityDetail::PlanUpdate {
            status,
            items: parse_plan_items(
                item.get("items")
                    .or_else(|| item.get("entries"))
                    .unwrap_or(&Value::Null),
            ),
        },
        _ => return None,
    };
    Some(AgentActivity { id, detail })
}

pub fn claude_tool_activity(
    call_id: &str,
    tool_name: &str,
    input: &Value,
    status: ActivityStatus,
) -> Option<AgentActivity> {
    let id = format!("activity-{call_id}");
    let detail = match tool_name {
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => {
            let path = input["file_path"]
                .as_str()
                .or_else(|| input["notebook_path"].as_str())
                .or_else(|| input["path"].as_str())
                .unwrap_or_default()
                .trim();
            if path.is_empty() {
                return None;
            }
            let kind = if tool_name == "Write" {
                FileChangeKind::Add
            } else {
                FileChangeKind::Update
            };
            ActivityDetail::FileChange {
                status,
                changes: vec![FileChange {
                    path: path.to_owned(),
                    kind,
                }],
            }
        }
        "WebSearch" => ActivityDetail::WebSearch {
            status,
            query: input["query"].as_str().unwrap_or_default().to_owned(),
        },
        "TodoWrite" => ActivityDetail::PlanUpdate {
            status,
            items: parse_plan_items(&input["todos"]),
        },
        _ => return None,
    };
    Some(AgentActivity { id, detail })
}

pub fn acp_plan_activity(update: &Value) -> Option<AgentActivity> {
    let entries = update.get("entries").or_else(|| update.get("items"))?;
    let items = parse_plan_items(entries);
    if items.is_empty() {
        return None;
    }
    let all_done = items.iter().all(|i| i.completed);
    Some(AgentActivity {
        id: "acp-plan".to_owned(),
        detail: ActivityDetail::PlanUpdate {
            status: if all_done {
                ActivityStatus::Completed
            } else {
                ActivityStatus::Running
            },
            items,
        },
    })
}

pub fn warning_activity(id: impl Into<String>, message: impl Into<String>) -> AgentActivity {
    AgentActivity {
        id: id.into(),
        detail: ActivityDetail::Warning {
            status: ActivityStatus::Completed,
            message: message.into(),
        },
    }
}
