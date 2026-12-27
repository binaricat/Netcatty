//! App-layer routing for `vault.host-sftp` (`vault.sftp.*`).
//!
//! Resolves a plugin's durable host binding to a saved SSH host on the UI thread,
//! builds an `SshConnectConfig` via the existing SFTP config builder (never exposing
//! credentials to the plugin), and delegates bounded execution to
//! `HostBindings::sftp` on Tokio.

use super::*;
use std::sync::Arc;

impl NetcattyShell {
    pub(super) fn plugin_host_sftp_request(
        &mut self,
        request: PluginRequest,
        cx: &mut Context<Self>,
    ) {
        let expected = match request.method {
            "vault.sftp.listDir" | "vault.sftp.stat" | "vault.sftp.readFile" => "sftp.read",
            "vault.sftp.writeFile" | "vault.sftp.mkdir" | "vault.sftp.delete" => "sftp.write",
            _ => {
                request.deny();
                return;
            }
        };
        if request.permission != expected
            || request.ask
            || self.app_locked
            || self.app_lock_runtime.read(cx).is_locked()
            || request.cancellation.is_cancelled()
        {
            request.deny();
            return;
        }
        let params = request.args[0].clone();
        let token = params["hostBindingToken"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let Some(host) = self.bound_host(&request, &token, true) else {
            request.respond(Err("Select a saved host first"));
            return;
        };
        if host.protocol != HostProtocol::Ssh {
            request.respond(Err("Select an SSH host"));
            return;
        }
        let Some(mut cfg) = self.sftp_ssh_config(host, "") else {
            request.respond(Err("SSH configuration unavailable"));
            return;
        };
        cfg.session_id = format!("plugin-sftp-{}", uuid::Uuid::new_v4());
        cfg.agent_forwarding = false;

        let host_id = host.id.clone();
        let endpoint_sig = vault::endpoint(host);
        let keys = self.workspace_controller.sessions.host_key_store();
        let method = request.method;
        let bindings = Arc::clone(&request.bindings);
        let cancel = request.cancellation.clone();

        TokioRuntime::handle(cx).spawn(async move {
            let result = bindings
                .sftp
                .execute(
                    &token,
                    cfg,
                    keys,
                    method,
                    &params,
                    cancel.clone(),
                    || !cancel.is_cancelled() && bindings.matches(&token, &host_id, &endpoint_sig),
                )
                .await;
            request.respond(result.map(Some));
        });
    }
}

/// Host-owned localized approval copy for `vault.sftp.*` operations.
/// Never interpolates plugin-supplied remote paths or data.
pub(super) fn approval(locale: &str, method: &str) -> Option<(&'static str, &'static str)> {
    let index = match method {
        "vault.sftp.listDir" => 0,
        "vault.sftp.stat" => 1,
        "vault.sftp.readFile" => 2,
        "vault.sftp.writeFile" => 3,
        "vault.sftp.mkdir" => 4,
        "vault.sftp.delete" => 5,
        _ => return None,
    };
    let (titles, read_body, write_body) = match locale {
        "zh-CN" => (
            [
                "允许通过 SFTP 列出远程目录？",
                "允许通过 SFTP 查看远程文件属性？",
                "允许通过 SFTP 读取远程文件？",
                "允许通过 SFTP 写入远程文件？",
                "允许通过 SFTP 创建远程目录？",
                "允许通过 SFTP 删除远程文件或目录？",
            ],
            "插件将通过已绑定主机的 SFTP 连接读取远程文件或目录元数据，不会获得主机密码或私钥。",
            "这会修改或删除已绑定远程服务器上的文件或目录，操作不可自动撤销。",
        ),
        "zh-TW" => (
            [
                "允許透過 SFTP 列出遠端目錄？",
                "允許透過 SFTP 檢視遠端檔案屬性？",
                "允許透過 SFTP 讀取遠端檔案？",
                "允許透過 SFTP 寫入遠端檔案？",
                "允許透過 SFTP 建立遠端目錄？",
                "允許透過 SFTP 刪除遠端檔案或目錄？",
            ],
            "外掛將透過已綁定主機的 SFTP 連線讀取遠端檔案或目錄中繼資料，不會取得主機密碼或私鑰。",
            "這會修改或刪除已綁定遠端伺服器上的檔案或目錄，操作無法自動復原。",
        ),
        "es" => (
            [
                "¿Permitir listar un directorio remoto por SFTP?",
                "¿Permitir consultar atributos de un archivo remoto por SFTP?",
                "¿Permitir leer un archivo remoto por SFTP?",
                "¿Permitir escribir un archivo remoto por SFTP?",
                "¿Permitir crear un directorio remoto por SFTP?",
                "¿Permitir eliminar un archivo o directorio remoto por SFTP?",
            ],
            "El complemento leerá archivos o metadatos remotos mediante la sesión SFTP del servidor vinculado sin recibir contraseñas ni claves privadas.",
            "Esto modifica o elimina archivos o directorios en el servidor remoto vinculado.",
        ),
        "ru" => (
            [
                "Разрешить просмотр удалённого каталога по SFTP?",
                "Разрешить получение сведений об удалённом файле по SFTP?",
                "Разрешить чтение удалённого файла по SFTP?",
                "Разрешить запись удалённого файла по SFTP?",
                "Разрешить создание удалённого каталога по SFTP?",
                "Разрешить удаление удалённого файла или каталога по SFTP?",
            ],
            "Плагин получит доступ на чтение файлов или метаданных по SFTP на привязанном сервере без доступа к паролям и приватным ключам.",
            "Это изменит или удалит файлы или каталоги на привязанном удалённом сервере.",
        ),
        _ => (
            [
                "Allow listing a remote directory over SFTP?",
                "Allow checking remote file metadata over SFTP?",
                "Allow reading a remote file over SFTP?",
                "Allow writing a remote file over SFTP?",
                "Allow creating a remote directory over SFTP?",
                "Allow deleting a remote file or directory over SFTP?",
            ],
            "The plugin will read remote files or directory metadata over SFTP on a bound server without receiving passwords or private keys.",
            "This modifies or deletes files or directories on a bound remote server.",
        ),
    };
    Some((titles[index], if index < 3 { read_body } else { write_body }))
}

#[cfg(test)]
#[path = "host_sftp_tests.rs"]
mod tests;
