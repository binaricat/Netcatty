//! Keep native pickers in the shell. The worker supplies the file table and
//! owns its lifetime. Never derive a file grant from a plugin ID or JS path.
use super::*;
use netcatty_transport::plugin_host::{FilePicker, PluginFiles};
use std::path::Path;

const MAX_PLUGIN_FILE_BYTES: u64 = PluginFiles::MAX_FILE_BYTES;
const UNAVAILABLE: &str = "File handle unavailable";
type Outcome = Result<Option<Json>, &'static str>;

fn arg<'a>(args: &'a Json, key: &str) -> &'a str {
    args[0][key]
        .as_str()
        .or_else(|| args[0].as_str())
        .unwrap_or_default()
}

fn limit(args: &Json) -> u64 {
    args[0]["maxBytes"]
        .as_u64()
        .unwrap_or(MAX_PLUGIN_FILE_BYTES)
        .min(MAX_PLUGIN_FILE_BYTES)
}

fn begin(files: &PluginFiles, id: &str, args: &Json, write: bool) -> Outcome {
    let file = files.access(id)?;
    let (transfer, size) = if write {
        let size = args[0]["size"].as_u64().ok_or("Missing file size")?;
        (file.begin_write(size)?, size)
    } else {
        file.begin_read(limit(args))?
    };
    let name = file
        .path()
        .file_name()
        .ok_or(UNAVAILABLE)?
        .to_string_lossy();
    Ok(Some(
        json!({"handleId":id, "name":name,"size":size,"transfer":transfer}),
    ))
}

fn selected(picker: FilePicker, path: &Path, args: &Json, save: bool) -> Outcome {
    let (files, id) = picker.selected(path)?;
    match begin(&files, &id, args, save) {
        Ok(Some(mut value)) => {
            value["cancelled"] = json!(false);
            Ok(Some(value))
        }
        other => {
            files.close(&id);
            other
        }
    }
}

fn file_action(files: &PluginFiles, method: &str, args: &Json) -> Outcome {
    let id = arg(args, "handleId");
    let token = arg(args, "bindingToken");
    match method {
        "ui.readFileHandle" | "ui.writeFileHandle" => {
            begin(files, id, args, method == "ui.writeFileHandle")
        }
        "ui.bindFileHandle" => {
            let (token, name) = files.bind(id)?;
            Ok(Some(json!({"bindingToken":token,"name":name})))
        }
        "ui.revokeFileBinding" => {
            files.revoke(token)?;
            Ok(None)
        }
        "ui.reopenFileHandle" => {
            let Some(id) = files.reopen(token)? else {
                return Ok(Some(json!({"found":false})));
            };
            match begin(files, &id, args, false) {
                Ok(Some(mut result)) => {
                    result["found"] = json!(true);
                    Ok(Some(result))
                }
                other => {
                    files.close(&id);
                    if matches!(other, Err(UNAVAILABLE)) {
                        Ok(Some(json!({"found":false})))
                    } else {
                        other
                    }
                }
            }
        }
        _ => Err("Unsupported file request"),
    }
}

impl NetcattyShell {
    pub(super) fn plugin_file_request(&self, request: PluginRequest, cx: &mut Context<Self>) {
        // Even a late native dialog result must go through the original worker.
        // Cancellation drops the pending payload immediately, before the OS
        // resolves its dialog. Only user-selected filesystem paths reach IO.
        let open = request.method == "ui.openFile";
        let save = request.method == "ui.saveFile";
        if !open && !save {
            if request.method == "ui.closeFileHandle" {
                if let Some(files) = request.files.upgrade() {
                    files.close(arg(&request.args, "handleId"));
                }
                request.respond(Ok(None));
                return;
            }
            cx.background_executor()
                .spawn(async move {
                    let Some(files) = request.files.upgrade() else {
                        return;
                    };
                    if matches!(request.method, "ui.readFileHandle" | "ui.writeFileHandle") {
                        if let Some(transfer) = request.args[0]["transfer"].as_str() {
                            let result =
                                files
                                    .access(arg(&request.args, "handleId"))
                                    .and_then(|file| {
                                        file.chunk(transfer, request.payload_bytes.as_deref())
                                    });
                            request.respond_bytes(result);
                            return;
                        }
                    }
                    let result = file_action(&files, request.method, &request.args);
                    request.respond(result);
                })
                .detach();
            return;
        }
        let files = request.files.clone();
        let prepare = cx
            .background_executor()
            .spawn(async move { files.upgrade().ok_or(UNAVAILABLE)?.prepare_picker() });
        cx.spawn(async move |this, cx| {
            let result = tokio::select! {
                biased;
                _ = request.cancellation.cancelled() => return,
                result = prepare => result,
            };
            let picker = match result {
                Ok(picker) => picker,
                Err(error) => return request.respond(Err(error)),
            };
            let _ = this.update(cx, |_, cx| {
                if !request.cancellation.is_cancelled() {
                    Self::show_file_picker(request, picker, cx);
                }
            });
        })
        .detach();
    }

    fn show_file_picker(request: PluginRequest, authorization: FilePicker, cx: &mut Context<Self>) {
        let open = request.method == "ui.openFile";
        let save = !open;
        let opts = &request.args[0];
        let choose = if open {
            let picker = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: opts["title"].as_str().map(Into::into),
            });
            futures::future::Either::Left(
                async move { picker.await.ok()?.ok()??.into_iter().next() },
            )
        } else {
            let name = opts["defaultName"]
                .as_str()
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= 255
                        && !s.contains(['/', '\\', ':', '\0'])
                        && !s.starts_with('.')
                })
                .unwrap_or("export.dat");
            if !opts["size"]
                .as_u64()
                .is_some_and(|size| size <= MAX_PLUGIN_FILE_BYTES)
            {
                request.respond(Err("Invalid file size"));
                return;
            }
            let dir = dirs::download_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_default();
            let picker = cx.prompt_for_new_path(&dir, Some(name));
            futures::future::Either::Right(async move { picker.await.ok()?.ok()? })
        };
        cx.spawn(async move |_, cx| {
            let chosen = tokio::select! {
                biased;
                _=request.cancellation.cancelled()=>return,
                _=authorization.revoked()=>return request.respond(Err(UNAVAILABLE)),
                chosen=choose=>chosen,
            };
            let Some(path) = chosen else {
                request.respond(Ok(Some(json!({"cancelled":true}))));
                return;
            };
            cx.background_executor()
                .spawn(async move {
                    let result = selected(authorization, &path, &request.args, save);
                    request.respond(result);
                })
                .await;
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
