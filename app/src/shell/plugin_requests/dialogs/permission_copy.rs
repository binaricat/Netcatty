//! Host-owned localized permission dialog copy & structured resource scope formatting.
//!
//! Parity with Electron `PluginPermissionHost.tsx`:
//! - Uses `describe_plugin_permission_localized` for generic `request.ask` dialogs.
//! - Renders a structured resource scope list (filtering out `"*"` and internal `"selected:*"`
//!   keys while displaying target metadata such as endpoint, URL, command, credential key, or
//!   selected context summary).

use netcatty_domain::plugin_market::describe_plugin_permission_localized;
use netcatty_transport::plugin_host::PluginRequest;

// Only the host operation identifies the action. Never interpolate
// object keys, revisions, credentials, configuration or guest error text.
pub(super) fn sync_prompt_title(locale: &str, operation: &str) -> Option<&'static str> {
    let [en, zh_cn, zh_tw, es, ru] = match operation {
        "connect" => [
            "Connect to the sync provider?",
            "连接同步服务？",
            "連線到同步服務？",
            "¿Conectar con el proveedor de sincronización?",
            "Подключиться к службе синхронизации?",
        ],
        "disconnect" => [
            "Disconnect from the sync provider?",
            "断开同步服务？",
            "中斷同步服務連線？",
            "¿Desconectar del proveedor de sincronización?",
            "Отключиться от службы синхронизации?",
        ],
        "getAccount" => [
            "View the current sync account?",
            "查看当前同步账户？",
            "檢視目前的同步帳號？",
            "¿Consultar la cuenta de sincronización actual?",
            "Посмотреть текущую учётную запись синхронизации?",
        ],
        "getCapabilities" => [
            "Check which sync features are supported?",
            "查看支持的同步功能？",
            "檢視支援的同步功能？",
            "¿Consultar las funciones de sincronización disponibles?",
            "Проверить доступные функции синхронизации?",
        ],
        "readObject" => [
            "Read an encrypted sync file?",
            "读取加密的同步文件？",
            "讀取加密的同步檔案？",
            "¿Leer un archivo de sincronización cifrado?",
            "Прочитать зашифрованный файл синхронизации?",
        ],
        "writeObject" => [
            "Upload or replace an encrypted sync file?",
            "上传或覆盖加密的同步文件？",
            "上傳或覆寫加密的同步檔案？",
            "¿Subir o reemplazar un archivo de sincronización cifrado?",
            "Загрузить или заменить зашифрованный файл синхронизации?",
        ],
        "deleteObject" => [
            "Delete an encrypted sync file?",
            "删除加密的同步文件？",
            "刪除加密的同步檔案？",
            "¿Eliminar un archivo de sincronización cifrado?",
            "Удалить зашифрованный файл синхронизации?",
        ],
        _ => return None,
    };
    Some(match locale {
        "zh-CN" => zh_cn,
        "zh-TW" => zh_tw,
        "es" => es,
        "ru" => ru,
        _ => en,
    })
}

pub(super) fn input_hint(locale: &str, authentication: bool) -> &'static str {
    let (regular, challenge) = match locale {
        "zh-CN" => ("请输入单行文本，最多 4096 个 UTF-8 字节。", "请输入 1 至 8192 个字符，不能换行。"),
        "zh-TW" => ("請輸入單行文字，最多 4096 個 UTF-8 位元組。", "請輸入 1 至 8192 個字元，不可換行。"),
        "es" => ("Escribe una sola línea de hasta 4096 bytes UTF-8.", "Escribe de 1 a 8192 caracteres en una sola línea."),
        "ru" => ("Введите одну строку до 4096 байт в UTF-8.", "Введите от 1 до 8192 символов в одной строке."),
        "ar" => ("أدخل سطرًا واحدًا بحد أقصى 4096 بايت بترميز UTF-8.", "أدخل من 1 إلى 8192 حرفًا في سطر واحد."),
        _ => ("Enter a single line of up to 4096 UTF-8 bytes.", "Enter 1 to 8192 characters on one line."),
    };
    if authentication { challenge } else { regular }
}

pub(super) fn allow_for_session_label(locale: &str) -> &'static str {
    match locale {
        "zh-CN" => "允许此会话",
        "zh-TW" => "允許此工作階段",
        "es" => "Permitir en esta sesión",
        "ru" => "Разрешить для сеанса",
        _ => "Allow for this session",
    }
}

pub(super) fn loopback_access_note(locale: &str) -> &'static str {
    match locale {
        "zh-CN" => "（包含本地/回环访问）",
        "zh-TW" => "（包含本機/迴圈存取）",
        "es" => " (incluye acceso local/loopback)",
        "ru" => " (включая локальный/loopback доступ)",
        _ => " (includes local/loopback access)",
    }
}

pub(super) fn scope_heading(locale: &str) -> &'static str {
    match locale {
        "zh-CN" => "访问范围",
        "zh-TW" => "存取範圍",
        "es" => "Alcance del recurso",
        "ru" => "Область ресурса",
        _ => "Resource scope",
    }
}

pub(super) struct LocalizedAskCopy {
    pub title: &'static str,
    pub description: &'static str,
    pub resources: Vec<String>,
}

/// Build localized title, description, and structured resource scope items for the
/// generic `request.ask` fallback (parity with Electron `PluginPermissionHost.tsx`).
pub(super) fn generic_ask_copy(
    request: &PluginRequest,
    locale: &str,
    selected_label: Option<String>,
) -> LocalizedAskCopy {
    let detail = describe_plugin_permission_localized(request.permission, locale);
    let a = &request.args;
    let mut resources = Vec::new();
    if request.resource != "*" && !request.resource.starts_with("selected:") {
        resources.push(request.resource.clone());
    }
    if let Some(label) = selected_label {
        resources.push(label);
    }
    if request.method == "credentials.createLease" {
        if let Some(purpose) = a[1]["purpose"].as_str() {
            resources.push(purpose.to_owned());
        }
        if let Some(op_id) = a[1]["operationId"].as_str() {
            resources.push(op_id.to_owned());
        }
        if let Some(key) = a[0]["key"].as_str().or_else(|| a[0]["id"].as_str()) {
            resources.push(key.to_owned());
        }
    } else if let Some(command) = a[0]["command"].as_str() {
        resources.push(command.to_owned());
    } else if let Some(endpoint) = a[0]["endpoint"].as_str() {
        let local_note = if a[0]["allowLocal"] == true {
            loopback_access_note(locale)
        } else {
            ""
        };
        let entry = format!("{endpoint}{local_note}");
        if !resources.contains(&entry) {
            resources.push(entry);
        }
    } else if let Some(url) = a[0]["url"].as_str() {
        if !resources.iter().any(|r| r == url) {
            resources.push(url.to_owned());
        }
    }
    LocalizedAskCopy {
        title: detail.label,
        description: detail.description,
        resources,
    }
}

#[cfg(test)]
mod sync_prompt_tests {
    use super::{allow_for_session_label, scope_heading, sync_prompt_title};
    use std::collections::HashSet;

    #[test]
    fn every_sync_approval_has_a_distinct_localized_title() {
        for locale in ["en", "zh-CN", "zh-TW", "es", "ru"] {
            let mut titles = HashSet::new();
            for operation in [
                "connect",
                "disconnect",
                "getAccount",
                "getCapabilities",
                "readObject",
                "writeObject",
                "deleteObject",
            ] {
                let title = sync_prompt_title(locale, operation).unwrap();
                assert!(!title.is_empty());
                assert!(titles.insert(title), "{locale} repeated {title}");
                if locale != "en" {
                    assert_ne!(Some(title), sync_prompt_title("en", operation));
                }
            }
            assert!(!allow_for_session_label(locale).is_empty());
            assert!(!scope_heading(locale).is_empty());
        }
    }

    #[test]
    fn sync_prompts_only_accept_fixed_operation_names() {
        for value in [
            "",
            "unknown",
            "deleteObject?token=private",
            "readObject\0key",
        ] {
            assert!(sync_prompt_title("en", value).is_none());
        }
        assert_eq!(
            sync_prompt_title("unknown", "deleteObject"),
            Some("Delete an encrypted sync file?")
        );
    }
}
