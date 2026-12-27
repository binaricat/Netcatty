use super::*;

impl NetcattyShell {
    pub(super) fn plugin_snippet_action(&mut self, request: PluginRequest, cx: &mut Context<Self>) {
        let params = &request.args[0];
        let expected = match request.method {
            "snippets.list" | "snippets.get" => "snippets.read",
            "snippets.save" | "snippets.delete" => "snippets.write",
            _ => {
                request.deny();
                return;
            }
        };
        if request.permission != expected
            || request.ask
            || self.app_locked
            || request.cancellation.is_cancelled()
        {
            request.deny();
            return;
        }
        if expected == "snippets.write"
            && params["id"].as_str().is_some_and(|id| {
                let rows = &self.vault_subpages.snippets;
                rows.editing_id.as_deref() == Some(id)
                    || rows.run_modal_item_id.as_deref() == Some(id)
                    || self
                        .quick_script_editor
                        .as_ref()
                        .is_some_and(|edit| edit.original.id == id)
                    || self.script_library.editing_command(id)
            })
        {
            request.respond(Err("Snippet is being edited or run"));
            return;
        }
        let Some(vault) = self.vault_runtime.as_mut() else {
            request.respond(Err("Vault unavailable"));
            return;
        };
        let (result, changed) = match vault.plugin_snippet_request(request.method, params, || {
            request.cancellation.is_cancelled()
        }) {
            Ok(result) => result,
            Err(error) => {
                request.respond(Err(error));
                return;
            }
        };
        if let Some(id) = changed {
            let rows = &mut self.vault_subpages.snippets;
            vault.refresh_snippet_row(rows, &id);
            Self::refresh_compose_snippets(rows, cx);
            if request.method == "snippets.delete" {
                self.side_panel_state
                    .scripts
                    .selected_snippet_ids
                    .remove(&id);
            }
            self.sync_script_library();
            cx.notify();
        }
        request.respond(Ok(Some(result)));
    }
}

// The guest supplies neither permission copy nor a command preview. Command
// text can contain secrets. Keep each permission specific to this operation.
pub(super) fn approval(locale: &str, method: &str) -> Option<(&'static str, &'static str)> {
    let index = match method {
        "snippets.list" => 0,
        "snippets.get" => 1,
        "snippets.save" => 2,
        "snippets.delete" => 3,
        _ => return None,
    };
    let (titles,read,write) = match locale {
        "zh-CN" => (
            [
                "允许列出保存的片段和脚本？",
                "允许读取一个片段或脚本？",
                "允许创建或更新一个片段或脚本？",
                "允许删除一个片段或脚本？",
            ],
            "插件将收到命令和脚本的内容，其中可能包含敏感信息。",
            "这会修改你的片段库，其中可能包含自动运行的脚本。",
        ),
        "zh-TW" => (
            [
                "允許列出儲存的片段和指令碼？",
                "允許讀取一個片段或指令碼？",
                "允許建立或更新一個片段或指令碼？",
                "允許刪除一個片段或指令碼？",
            ],
            "外掛將收到命令和指令碼的內容，其中可能包含敏感資訊。",
            "這會修改你的片段庫，其中可能包含自動執行的指令碼。",
        ),
        "es" => (
            [
                "¿Permitir listar los fragmentos y scripts guardados?",
                "¿Permitir leer un fragmento o script?",
                "¿Permitir crear o actualizar un fragmento o script?",
                "¿Permitir eliminar un fragmento o script?",
            ],
            "El complemento recibirá el contenido de comandos y scripts, que puede incluir datos confidenciales.",
            "Esto modifica tu biblioteca, que puede contener scripts de ejecución automática.",
        ),
        "ru" => (
            [
                "Разрешить получить список сохранённых фрагментов и скриптов?",
                "Разрешить прочитать фрагмент или скрипт?",
                "Разрешить создать или изменить фрагмент или скрипт?",
                "Разрешить удалить фрагмент или скрипт?",
            ],
            "Плагин получит содержимое команд и скриптов, включая возможные конфиденциальные данные.",
            "Это изменит вашу библиотеку, которая может содержать автоматически запускаемые скрипты.",
        ),
        _ => (
            [
                "Allow listing saved snippets and scripts?",
                "Allow reading a snippet or script?",
                "Allow creating or updating a snippet or script?",
                "Allow deleting a snippet or script?",
            ],
            "The plugin will receive command and script contents, which may include sensitive information.",
            "This changes your library, which may include scripts that run automatically.",
        ),
    };
    Some((titles[index], if index < 2 { read } else { write }))
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn snippet_approvals_use_distinct_host_owned_descriptions() {
    for locale in ["en", "zh-CN", "zh-TW", "es", "ru"] {
        let mut titles = std::collections::HashSet::new();
        for method in [
            "snippets.list",
            "snippets.get",
            "snippets.save",
            "snippets.delete",
        ] {
            let (title, body) = approval(locale, method).unwrap();
            assert!(titles.insert(title));
            assert!(!body.is_empty());
        }
        assert!(approval(locale, "snippets.untrusted").is_none());
    }
}
