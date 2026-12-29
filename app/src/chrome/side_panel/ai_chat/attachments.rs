mod file_type;
mod svg;
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use netcatty_transport::types::AiMessageFile;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub(crate) struct ChatFile {
    pub(super) id: uuid::Uuid,
    pub(crate) file: Arc<AiMessageFile>,
    pub(crate) path: Option<PathBuf>,
    pub(crate) size: usize,
    preview: Option<Arc<Image>>,
    image_dimensions: Option<netcatty_chat_ui::ai::AiImageDimensions>,
    available: bool,
    local_attachment: Option<String>,
    pub(super) note_id: Option<String>,
    note_title: Option<String>,
    terminal_selection: bool,
    line_count: Option<u64>,
    preview_text: Option<String>,
}

fn preview_image(
    image: Image,
) -> (
    Option<Arc<Image>>,
    Option<netcatty_chat_ui::ai::AiImageDimensions>,
) {
    if image.format == ImageFormat::Svg {
        return svg::prepare(&image.bytes).map_or((None, None), |(bytes, geometry)| {
            (
                Some(Arc::new(Image::from_bytes(ImageFormat::Svg, bytes))),
                Some(geometry),
            )
        });
    }
    // A recognizable MIME type can still carry truncated or unrelated bytes.
    let decoded = image::ImageReader::new(std::io::Cursor::new(&image.bytes))
        .with_guessed_format()
        .ok()
        .and_then(|reader| reader.into_dimensions().ok());
    decoded.map_or((None, None), |(width, height)| {
        (
            Some(Arc::new(image)),
            Some(netcatty_chat_ui::ai::AiImageDimensions {
                width: Some(width as f32),
                height: Some(height as f32),
                ratio: None,
            }),
        )
    })
}

fn file_preview(
    mime: &str,
    bytes: Vec<u8>,
) -> (
    Option<Arc<Image>>,
    Option<netcatty_chat_ui::ai::AiImageDimensions>,
) {
    if let Some(format) = ImageFormat::from_mime_type(mime) {
        return preview_image(Image::from_bytes(format, bytes));
    }
    #[cfg(target_os = "macos")]
    if mime.eq_ignore_ascii_case("image/avif") {
        use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
        use objc2_foundation::{NSData, NSDictionary};
        // GPUI's image enum lacks AVIF. Convert only the display copy.
        let data = NSData::with_bytes(&bytes);
        let png = NSBitmapImageRep::imageRepWithData(&data).and_then(|bitmap| {
            // An empty, correctly typed dictionary requests default PNG encoding.
            unsafe {
                bitmap.representationUsingType_properties(
                    NSBitmapImageFileType::PNG,
                    &NSDictionary::new(),
                )
            }
        });
        return png.map_or((None, None), |data| {
            preview_image(Image::from_bytes(ImageFormat::Png, data.to_vec()))
        });
    }
    (None, None)
}

impl ChatFile {
    pub(super) fn terminal_selection(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let title = format!(
            "terminal-selection-{}.log",
            chrono::Local::now().format("%Y-%m-%d-%H-%M-%S")
        );
        let first = text
            .lines()
            .find(|s| !s.trim().is_empty())
            .unwrap_or_default();
        let preview = if first.encode_utf16().count() > 80 {
            format!("{}...", utf16_prefix(first, 79))
        } else {
            first.to_owned()
        };
        Self::from_record(
            &json!({"filename":title,"mediaType":"text/plain","base64Data":STANDARD.encode(text),
            "terminalSelection":true,"lineCount":text.lines().count(),"previewText":preview}),
        )
    }
    pub(super) fn record(&self) -> Value {
        let mut r = self.summary();
        if let Some(id) = &self.note_id {
            r["vaultNoteId"] = json!(id);
            if let Some(title) = &self.note_title {
                r["vaultNoteTitle"] = json!(title);
            }
        }
        if self.terminal_selection {
            r["terminalSelection"] = json!(true);
            if let Some(count) = self.line_count {
                r["lineCount"] = json!(count);
            }
            if let Some(text) = &self.preview_text {
                r["previewText"] = json!(text);
            }
        }
        if let Some(id) = &self.local_attachment {
            r["localAttachment"] = json!(id);
            r["base64Data"] = json!("");
        } else {
            r["base64Data"] = json!(self.file.base64_data);
        }
        if !self.available && self.local_attachment.is_none() {
            r["contentUnavailable"] = json!(true);
        }
        r
    }
    pub(crate) fn from_record(row: &Value) -> Option<Self> {
        let mut content = row["base64Data"].as_str().map(str::to_owned);
        if let Some(id) = row["localAttachment"].as_str().filter(|_| row["contentUnavailable"] != true) {
            content = netcatty_domain::FileVaultStore::default_isolated().ok()?.chat_attachment(id);
        }
        let present = content.is_some();
        let file = AiMessageFile {
            filename: row["filename"].as_str().unwrap_or_default().to_owned(),
            media_type: row["mediaType"].as_str()?.to_owned(),
            base64_data: content.unwrap_or_default(),
        };
        let bytes = STANDARD.decode(&file.base64_data).ok();
        let available =
            bytes.is_some() && row["contentUnavailable"] != true && present;
        let size = bytes.as_ref().map(Vec::len).unwrap_or(0);
        let path = available
            .then(|| row["filePath"].as_str().map(PathBuf::from))
            .flatten();
        let (preview, image_dimensions) = bytes
            .filter(|b| available && !b.is_empty())
            .map_or((None, None), |bytes| file_preview(&file.media_type, bytes));
        Some(Self {
            id: uuid::Uuid::new_v4(),
            file: Arc::new(file),
            size,
            path,
            image_dimensions,
            preview,
            available,
            local_attachment: row["localAttachment"].as_str().map(str::to_owned),
            note_id: row["vaultNoteId"]
                .as_str()
                .filter(|v| !v.is_empty())
                .map(str::to_owned),
            note_title: row["vaultNoteTitle"].as_str().map(str::to_owned),
            terminal_selection: row["terminalSelection"].as_bool().unwrap_or(false),
            line_count: row["lineCount"].as_u64(),
            preview_text: row["previewText"].as_str().map(str::to_owned),
        })
    }
    fn load(path: PathBuf, images_only: bool) -> std::io::Result<Option<Self>> {
        const MAX_ATTACHMENT_BYTES: u64 = 20 * 1024 * 1024;
        let meta = std::fs::metadata(&path)?;
        if !meta.is_file() {
            return Ok(None);
        }
        if meta.len() > MAX_ATTACHMENT_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Attachment is too large (limit 20 MB). Choose a smaller file.",
            ));
        }
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let media_type = file_type::for_path(&path);
        if media_type.starts_with("audio/")
            || media_type.starts_with("video/")
            || (images_only && !media_type.starts_with("image/"))
        {
            return Ok(None);
        }
        let bytes = std::fs::read(&path)?;
        let size = bytes.len();
        let file = Arc::new(AiMessageFile {
            filename: name,
            media_type: media_type.clone(),
            base64_data: STANDARD.encode(&bytes),
        });
        let (preview, image_dimensions) = file_preview(&media_type, bytes);
        Ok(Some(Self {
            id: uuid::Uuid::new_v4(),
            file,
            path: Some(path),
            size,
            image_dimensions,
            preview,
            available: true,
            local_attachment: None,
            note_id: None,
            note_title: None,
            terminal_selection: false,
            line_count: None,
            preview_text: None,
        }))
    }
    pub(super) fn fallback_title(files: &[Self]) -> &str {
        files
            .iter()
            .filter(|file| file.note_id.is_some())
            .filter_map(|file| file.note_title.as_deref())
            .find(|title| !title.is_empty())
            .or_else(|| {
                files
                    .iter()
                    .find(|file| file.is_image() && !file.file.filename.is_empty())
                    .map(|file| file.file.filename.as_str())
            })
            .unwrap_or_default()
    }

    pub(super) fn chip(&self) -> AiAttachmentChip {
        let unavailable =
            self.note_id.is_none() && (!self.available || self.file.base64_data.is_empty());
        let label = if self.terminal_selection {
            if self.file.filename.is_empty() {
                "terminal selection"
            } else {
                &self.file.filename
            }
        } else if self.note_id.is_some() {
            self.note_title
                .as_deref()
                .filter(|s| !s.is_empty())
                .or_else(|| (!self.file.filename.is_empty()).then_some(self.file.filename.as_str()))
                .unwrap_or("note")
        } else if !self.file.filename.is_empty() {
            &self.file.filename
        } else if self.is_image() && !unavailable {
            "image"
        } else {
            "file"
        };
        AiAttachmentChip {
            id: self.id.to_string().into(),
            unavailable,
            image_dimensions: self.image_dimensions,
            label: label.to_owned().into(),
            icon: if self.terminal_selection {
                IconName::SquareTerminal
            } else if self.note_id.is_some() {
                IconName::BookOpen
            } else if self.is_image() {
                IconName::Image
            } else {
                IconName::FileText
            },
            preview: if self.terminal_selection || self.note_id.is_some() {
                None
            } else {
                self.preview.clone()
            },
        }
    }
    pub(super) fn composer_chip(&self, labels: netcatty_ui::i18n::Messages) -> AiAttachmentChip {
        let mut chip = self.chip();
        if self.terminal_selection {
            let mut title = labels
                .text("ai.chat.terminalSelectionAttachment")
                .to_owned();
            if let Some(lines) = self.line_count.filter(|n| *n > 0) {
                title.push_str(" · ");
                title.push_str(
                    &labels
                        .text("ai.chat.terminalSelectionLines")
                        .replace("{count}", &lines.to_string()),
                );
            }
            chip.label = title.into();
        }
        if !self.terminal_selection && self.note_id.is_some() {
            chip.label = self
                .note_title
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(&self.file.filename)
                .to_owned()
                .into();
        }
        chip
    }
    pub(super) fn can_send_without_text(&self) -> bool {
        self.note_id.is_some() || self.terminal_selection || self.is_image()
    }
    pub(super) fn inline(&self) -> bool {
        self.note_id.is_some() || self.terminal_selection
    }
    pub(super) fn is_image(&self) -> bool {
        self.file.media_type.starts_with("image/")
    }
    fn terminal_filename(&self, index: usize) -> std::borrow::Cow<'_, str> {
        if self.file.filename.is_empty() {
            format!("terminal-selection-{}.log", index + 1).into()
        } else {
            self.file.filename.as_str().into()
        }
    }
    fn replay_placeholder(&self, index: usize) -> String {
        let mut details = Vec::new();
        let kind = if self.terminal_selection {
            details.push(format!("filename={}", self.terminal_filename(index)));
            if let Some(n) = self.line_count {
                details.push(format!("lines={n}"));
            }
            if let Some(preview) = self
                .preview_text
                .as_deref()
                .filter(|p| self.available && !p.is_empty())
            {
                let preview = preview.split_whitespace().collect::<Vec<_>>().join(" ");
                let clipped = if preview.encode_utf16().count() > 120 {
                    format!("{}...", utf16_prefix(&preview, 117).trim_end())
                } else {
                    preview
                };
                details.push(format!("preview={clipped}"));
            }
            "terminal selection"
        } else {
            if !self.file.filename.is_empty() {
                details.push(format!("filename={}", self.file.filename));
            }
            if let Some(path) = self.path.as_ref().filter(|p| !p.as_os_str().is_empty()) {
                details.push(format!("path={}", path.display()));
            }
            details.push(format!("mediaType={}", self.file.media_type));
            if self.is_image() {
                "image attachment"
            } else {
                "file attachment"
            }
        };
        details.push(if self.available && !self.file.base64_data.is_empty() {
            format!("{} base64 chars", self.file.base64_data.len())
        } else {
            "content unavailable on this device".into()
        });
        format!(
            "[Historical {kind} omitted from replay: {}]",
            details.join(", ")
        )
    }
    fn summary(&self) -> Value {
        let mut row = json!({"filename":self.file.filename,"mediaType":self.file.media_type,"sizeBytes":self.size});
        if let Some(path) = &self.path {
            row["filePath"] = json!(path)
        }
        row
    }
}

fn utf16_prefix(text: &str, limit: usize) -> &str {
    let mut units = 0;
    for (byte, ch) in text.char_indices() {
        units += ch.len_utf16();
        if units > limit {
            return &text[..byte];
        }
    }
    text
}

pub(super) fn note_references(files: &[ChatFile]) -> Option<String> {
    let notes = files
        .iter()
        .filter_map(|f| {
            let mut row = json!({"noteId": f.note_id.as_ref()?});
            if let Some(title) = &f.note_title {
                row["title"] = json!(title);
            }
            Some(row)
        })
        .collect::<Vec<_>>();
    (!notes.is_empty()).then(||format!("[Vault note references: {}]\nUse vault_notes_get with each exact noteId to read the latest content before summarizing or editing. If unavailable, report that instead of choosing another note.", json!(notes)))
}

pub(super) fn prompt_with_files(text: &str, files: &[ChatFile], current: bool) -> String {
    if files.is_empty() {
        return text.to_owned();
    }
    let mut blocks = Vec::new();
    if !text.trim().is_empty() {
        blocks.push(text.to_owned());
    }
    if current {
        for (index, file) in files.iter().filter(|f| f.terminal_selection).enumerate() {
            if file.available {
                if let Ok(bytes) = STANDARD.decode(&file.file.base64_data) {
                    if !bytes.is_empty() {
                        blocks.push(format!(
                            "[Terminal selection: {}]\n{}",
                            file.terminal_filename(index),
                            String::from_utf8_lossy(&bytes)
                        ));
                    }
                }
            }
        }
        if let Some(notes) = note_references(files) {
            blocks.push(notes);
        }
        if blocks.is_empty() {
            return text.to_owned();
        }
    } else {
        blocks.extend(
            files
                .iter()
                .filter(|f| f.note_id.is_none())
                .enumerate()
                .map(|(index, f)| f.replay_placeholder(index)),
        );
        if let Some(notes) = note_references(files) {
            blocks.insert(0, notes);
        }
    }
    blocks.join("\n\n")
}

pub(crate) fn read(files: &[ChatFile], name: &str, args: &Value) -> Value {
    if name == "list_attachments" {
        return json!({"ok":true,"attachments":files.iter().map(ChatFile::summary).collect::<Vec<_>>()});
    }
    let path = args["filePath"].as_str().unwrap_or_default().trim();
    let filename = args["filename"].as_str().unwrap_or_default().trim();
    if path.is_empty() && filename.is_empty() {
        return json!({"ok":false,"error":"filePath or filename is required."});
    }
    let Some(item) = files.iter().find(|f| {
        (!path.is_empty() && f.path.as_deref() == Some(Path::new(path)))
            || f.file.filename == filename
    }) else {
        return json!({"ok":false,"error":"Attachment is not registered for this chat session."});
    };
    if args["maxBytes"]
        .as_u64()
        .is_some_and(|limit| item.size as u64 > limit)
    {
        return json!({"ok":false,"error":"Attachment exceeds the requested size limit."});
    }
    let mut row = item.summary();
    row["ok"] = json!(true);
    row["base64Data"] = json!(item.file.base64_data);
    let mime = &item.file.media_type;
    let suffix = Path::new(&item.file.filename)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let text_extension = matches!(
        suffix.as_str(),
        "txt"
            | "md"
            | "markdown"
            | "json"
            | "jsonc"
            | "jsonl"
            | "yaml"
            | "yml"
            | "toml"
            | "ini"
            | "csv"
            | "tsv"
            | "xml"
            | "html"
            | "css"
            | "js"
            | "jsx"
            | "ts"
            | "tsx"
            | "mjs"
            | "cjs"
            | "py"
            | "sh"
            | "bash"
            | "zsh"
            | "fish"
            | "rs"
            | "go"
            | "java"
            | "kt"
            | "rb"
            | "php"
            | "sql"
            | "log"
            | "conf"
            | "cfg"
            | "env"
            | "gitignore"
    );
    if text_extension
        || mime.starts_with("text/")
        || mime.ends_with("+json")
        || mime.ends_with("+xml")
        || matches!(
            mime.as_str(),
            "application/json"
                | "application/jsonl"
                | "application/toml"
                | "application/xml"
                | "application/javascript"
                | "application/x-javascript"
                | "application/typescript"
                | "application/yaml"
                | "application/x-yaml"
                | "application/csv"
                | "application/ndjson"
                | "application/x-ndjson"
        )
    {
        if let Ok(bytes) = STANDARD.decode(&item.file.base64_data) {
            row["text"] = json!(String::from_utf8_lossy(&bytes));
        }
    }
    row
}

fn image_dialog(label: &str) -> rfd::AsyncFileDialog {
    // The Electron input uses accept="image/*". Use the same MIME registry as
    // ChatFile::load, so the native panel offers the images we can attach.
    let extensions = mime_guess::get_extensions("image", "*").expect("image MIME extensions");
    rfd::AsyncFileDialog::new().add_filter(label, extensions)
}

pub(super) fn pick_files(
    runtime: Arc<Mutex<LiveAiPanelRuntime>>,
    images_only: bool,
    window: &mut Window,
    cx: &mut App,
) {
    use futures::{future::LocalBoxFuture, FutureExt as _};
    let generation = {
        let mut rt = runtime.lock();
        rt.close_popovers();
        rt.draft_stamp()
    };
    let selection: LocalBoxFuture<'static, Option<Vec<PathBuf>>> = if images_only && !cx.is_test() {
        let label = netcatty_ui::i18n::Messages::current(cx).text("ai.chat.menuImage");
        let dialog = image_dialog(label).set_parent(window);
        async move {
            dialog
                .pick_files()
                .await
                .map(|files| files.into_iter().map(|f| f.path().to_owned()).collect())
        }
        .boxed_local()
    } else {
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        async move { dialog.await.ok()?.ok()? }.boxed_local()
    };
    cx.refresh_windows();
    cx.spawn(async move |cx| {
        if let Some(paths) = selection.await {
            cx.update(|cx| {
                load_files(
                    runtime,
                    paths.into_iter().map(ChosenFile::Path),
                    images_only,
                    generation,
                    cx,
                )
            });
        }
    })
    .detach();
}

pub(super) fn add_paths(
    runtime: Arc<Mutex<LiveAiPanelRuntime>>,
    paths: Vec<PathBuf>,
    cx: &mut App,
) {
    let generation = runtime.lock().draft_stamp();
    load_files(
        runtime,
        paths.into_iter().map(ChosenFile::Path),
        false,
        generation,
        cx,
    )
}
enum ChosenFile {
    Path(PathBuf),
    ClipboardImage(Image),
}

impl ChosenFile {
    fn read(self, images_only: bool) -> std::io::Result<Option<ChatFile>> {
        match self {
            Self::Path(path) => ChatFile::load(path, images_only),
            Self::ClipboardImage(image) => {
                let mime = image.format.mime_type();
                let encoded = STANDARD.encode(&image.bytes);
                let size = image.bytes.len();
                let (preview, image_dimensions) = preview_image(image);
                let id = uuid::Uuid::new_v4();
                Ok(Some(ChatFile {
                    id,
                    file: Arc::new(AiMessageFile {
                        filename: format!("pasted-{id}.{}", mime.trim_start_matches("image/")),
                        media_type: mime.to_owned(),
                        base64_data: encoded,
                    }),
                    path: None,
                    size,
                    available: true,
                    image_dimensions,
                    preview,
                    local_attachment: None,
                    note_id: None,
                    note_title: None,
                    terminal_selection: false,
                    line_count: None,
                    preview_text: None,
                }))
            }
        }
    }
}

fn load_files(
    runtime: Arc<Mutex<LiveAiPanelRuntime>>,
    files: impl IntoIterator<Item = ChosenFile>,
    images_only: bool,
    generation: draft_scope::Stamp,
    cx: &mut App,
) {
    let reads = files
        .into_iter()
        .map(|file| {
            cx.background_executor().spawn(async move {
                match file.read(images_only) {
                    Ok(file) => file,
                    Err(error) => {
                        eprintln!("Failed to read chat attachment: {error}");
                        None
                    }
                }
            })
        })
        .collect::<Vec<_>>();
    cx.spawn(async move |cx| {
        let files = futures::future::join_all(reads).await;
        cx.update(|cx| {
            if let Some(draft) = runtime.lock().files_for_draft(&generation) {
                draft.extend(files.into_iter().flatten());
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

pub(super) fn paste(runtime: Arc<Mutex<LiveAiPanelRuntime>>, cx: &mut App) -> bool {
    let Some(item) = netcatty_ui::clipboard::read_with_files(cx) else {
        return false;
    };
    let mut files = Vec::new();
    for entry in item.into_entries() {
        match entry {
            ClipboardEntry::Image(image) => files.push(ChosenFile::ClipboardImage(image)),
            ClipboardEntry::ExternalPaths(paths) => {
                files.extend(paths.0.iter().cloned().map(ChosenFile::Path))
            }
            ClipboardEntry::String(_) => {}
        }
    }
    if files.is_empty() {
        return false;
    }
    let generation = runtime.lock().draft_stamp();
    load_files(runtime, files, false, generation, cx);
    true
}
pub(super) fn visible_files(messages: &[LiveChatMessage]) -> Vec<ChatFile> {
    let mut files: Vec<ChatFile> = Vec::new();
    for file in messages
        .iter()
        .flat_map(|m| &m.files)
        .filter(|f| f.available && !f.inline())
    {
        if let Some(previous) = files.iter_mut().find(|f| {
            if file.path.is_some() {
                f.path == file.path
            } else {
                f.path.is_none() && f.file.filename == file.file.filename
            }
        }) {
            *previous = file.clone()
        } else {
            files.push(file.clone())
        }
    }
    files
}

// Unrecognized user-configured models remain selectable. Match vision markers
// before the original text-only family expressions.
pub(super) fn text_only_model(model: &str) -> bool {
    netcatty_domain::model_vision::supports_vision(model) == Some(false)
}

#[cfg(test)]
mod replay_tests {
    use super::*;

    #[cfg(feature = "ui-tests")]
    #[::core::prelude::v1::test]
    fn same_name_attachment_reads_follow_the_selected_chat_after_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let store = ChatSessionStore::new(dir.path().into());
        let state = AiChatPanelState {
            terminal_scope: "local".into(),
            settings_dir: Some(dir.path().into()),
            vault_dir: Some(dir.path().into()),
            ..Default::default()
        };
        let path = |id: &str| dir.path().join(id).join("same.txt");
        for id in ["A", "B"] {
            std::fs::create_dir(dir.path().join(id)).unwrap();
            std::fs::write(path(id), "disk replacement").unwrap();
            store.save(json!({
                "id":id, "agentId":"catty", "title":id, "createdAt":1, "updatedAt":1,
                "scope":{"type":"terminal","targetId":"local"},
                "messages":[{"id":id,"role":"user","timestamp":1,"content":id,
                    "attachments":[{"filename":"same.txt","mediaType":"text/plain",
                        "filePath":path(id),"base64Data":STANDARD.encode(format!("snapshot {id}"))}]}]
            }), None).unwrap();
        }
        let mut app = TestAppContext::single();
        app.update(|cx| {
            gpui_kit::init(cx);
            netcatty_ui::init_markdown_editor(cx);
        });
        app.add_empty_window().update(|w, cx| {
            let owner = w.window_handle().window_id();
            let (panel, _) = ensure_ai_runtime(owner, &state, cx);
            let files = || visible_files(&panel.lock().reply.messages);
            let by_name = |files: &[ChatFile]| read(files, "read_attachment", &json!({"filename":"same.txt"}));
            for (id, other) in [("A", "B"), ("B", "A")] {
                global_manager::open(owner, &state, id, cx);
                assert_eq!(by_name(&files())["text"], format!("snapshot {id}"));
                assert_eq!(read(&files(), "read_attachment", &json!({"filePath":path(other)}))["ok"], false);
            }
            for id in ["A", "B"] {
                let ids = [id.to_owned()];
                store.remove_chats(&ids).unwrap();
                global_manager::forget(&state, &ids, cx);
                assert_eq!(read(&files(), "read_attachment", &json!({"filePath":path(id)}))["ok"], false);
                if id == "A" {
                    assert_eq!(by_name(&files())["text"], "snapshot B");
                } else {
                    assert_eq!(by_name(&files())["ok"], false);
                    assert!(files().is_empty());
                }
            }
        });
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn current_prompt_numbers_only_selections_and_keeps_note_identity_without_display_fallback() {
        let make = |value: Value| ChatFile::from_record(&value).unwrap();
        let files = [
            make(json!({"vaultNoteId":"n","mediaType":"text/markdown"})),
            make(json!({"mediaType":"application/pdf","contentUnavailable":true})),
            make(
                json!({"terminalSelection":true,"mediaType":"text/plain","base64Data":"dGV4dA=="}),
            ),
            make(
                json!({"terminalSelection":true,"mediaType":"text/plain","base64Data":"","contentUnavailable":true}),
            ),
        ];
        assert_eq!(
            prompt_with_files("   ", &files, true),
            r#"[Terminal selection: terminal-selection-1.log]
text

[Vault note references: [{"noteId":"n"}]]
Use vault_notes_get with each exact noteId to read the latest content before summarizing or editing. If unavailable, report that instead of choosing another note."#
        );
        assert_eq!(files[0].chip().label.as_ref(), "note");
        assert!(files[0].record().get("vaultNoteTitle").is_none());
    }
}
