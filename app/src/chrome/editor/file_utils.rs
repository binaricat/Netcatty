//! Pure SFTP/Editor file utilities ported from official Netcatty:
//! - `components/sftp/sftpEditorFileLimits.ts` (10 MB pre-read limit)
//! - `lib/sftpFileUtils.ts` (95+ binary extensions, 44 languages, path-contextual Nginx rules, FileAssociation)
//! - `components/editor/EditorWindowTabBar.tsx` (`CODE_EXTENSIONS_RE`)
//! - `components/editor/TextEditorPane.tsx` (`languageIdToMonaco`,
//!   `isTextEditorCommandWEnabled`, `bindTextEditorActions`)
//! - `components/editor/TextEditorTabView.tsx` (`getTextEditorTabShellStyle`)
//! - `application/state/editorTabStore.ts` (`normalizePath`)
//! - `infrastructure/monaco/monacoClipboardPaste.ts` (`buildMonacoPasteEdits`)

use std::collections::HashMap;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

/// Official built-in SFTP text editor maximum file size: 10 MB (`sftpEditorFileLimits.ts:1`).
pub const MAX_BUILTIN_SFTP_EDITOR_BYTES: u64 = 10 * 1024 * 1024;

/// Reject files larger than `MAX_BUILTIN_SFTP_EDITOR_BYTES` BEFORE reading them
/// (`components/sftp/sftpEditorFileLimits.ts:3-6`).
pub fn assert_sftp_file_fits_builtin_editor(size: Option<u64>) -> Result<(), String> {
    if let Some(bytes) = size {
        if bytes > MAX_BUILTIN_SFTP_EDITOR_BYTES {
            return Err(
                "This file is too large for the built-in editor (maximum 10 MB). Download it or open it with another app."
                    .to_string(),
            );
        }
    }
    Ok(())
}

/// Official `BINARY_EXTENSIONS` set (`lib/sftpFileUtils.ts:9-33`).
/// Files with these extensions should never be opened in the built-in text editor.
pub const BINARY_EXTENSIONS: &[&str] = &[
    // Images
    "jpg", "jpeg", "png", "gif", "bmp", "webp", "ico", "tiff", "tif",
    "heic", "heif", "avif", "jfif", "psd", "ai", "eps", "raw", "cr2", "nef",
    // Audio
    "mp3", "wav", "flac", "aac", "ogg", "wma", "m4a", "aiff", "opus",
    // Video
    "mp4", "avi", "mkv", "mov", "wmv", "flv", "webm", "m4v", "3gp", "mpeg", "mpg",
    // Archives
    "zip", "rar", "7z", "tar", "gz", "bz2", "xz", "lz", "lzma", "zst",
    "tgz", "tbz2", "txz", "cab", "iso", "dmg",
    // Executables
    "exe", "dll", "so", "dylib", "bin", "app", "msi", "deb", "rpm",
    "apk", "ipa", "jar", "war", "ear",
    // Documents (binary formats)
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp",
    // Fonts
    "ttf", "otf", "woff", "woff2", "eot",
    // Database
    "db", "sqlite", "sqlite3", "mdb", "accdb",
    // Object files
    "o", "obj", "pyc", "pyo", "class", "beam",
    // Other binary
    "swf", "fla", "blend", "unity3d", "unitypackage",
];

/// Official `CODE_EXTENSIONS_RE` extensions (`components/editor/EditorWindowTabBar.tsx:7`).
const CODE_EXTENSIONS: &[&str] = &[
    "js", "jsx", "ts", "tsx", "py", "rb", "go", "rs", "c", "cpp", "cs", "java", "php",
    "sh", "bash", "zsh", "fish", "lua", "r", "scala", "swift", "kt", "html", "css",
    "scss", "less", "json", "yaml", "yml", "toml", "xml", "sql", "graphql", "gql",
    "md", "mdx", "conf", "ini", "env", "tf", "hcl", "dockerfile",
];

/// Official `EXTENSION_TO_LANGUAGE` map (`lib/sftpFileUtils.ts:36-109`).
const EXTENSION_TO_LANGUAGE: &[(&str, &str)] = &[
    ("js", "javascript"),
    ("jsx", "javascript"),
    ("mjs", "javascript"),
    ("cjs", "javascript"),
    ("ts", "typescript"),
    ("tsx", "typescript"),
    ("py", "python"),
    ("pyw", "python"),
    ("pyi", "python"),
    ("sh", "shell"),
    ("bash", "shell"),
    ("zsh", "shell"),
    ("fish", "shell"),
    ("bat", "batch"),
    ("cmd", "batch"),
    ("ps1", "powershell"),
    ("psm1", "powershell"),
    ("c", "c"),
    ("cpp", "cpp"),
    ("h", "c"),
    ("hpp", "cpp"),
    ("cc", "cpp"),
    ("cxx", "cpp"),
    ("java", "java"),
    ("kt", "kotlin"),
    ("kts", "kotlin"),
    ("go", "go"),
    ("rs", "rust"),
    ("rb", "ruby"),
    ("php", "php"),
    ("pl", "perl"),
    ("lua", "lua"),
    ("r", "r"),
    ("swift", "swift"),
    ("dart", "dart"),
    ("cs", "csharp"),
    ("fs", "fsharp"),
    ("vb", "vb"),
    ("html", "html"),
    ("htm", "html"),
    ("xhtml", "html"),
    ("css", "css"),
    ("scss", "scss"),
    ("sass", "sass"),
    ("less", "less"),
    ("json", "json"),
    ("jsonc", "jsonc"),
    ("json5", "json5"),
    ("xml", "xml"),
    ("xsl", "xml"),
    ("xslt", "xml"),
    ("yml", "yaml"),
    ("yaml", "yaml"),
    ("toml", "toml"),
    ("ini", "ini"),
    ("conf", "ini"),
    ("cfg", "ini"),
    ("sql", "sql"),
    ("graphql", "graphql"),
    ("gql", "graphql"),
    ("md", "markdown"),
    ("markdown", "markdown"),
    ("mdx", "markdown"),
    ("txt", "plaintext"),
    ("log", "plaintext"),
    ("vue", "vue"),
    ("svelte", "svelte"),
    ("dockerfile", "dockerfile"),
    ("makefile", "makefile"),
    ("diff", "diff"),
    ("patch", "diff"),
];

/// All 44 canonical language IDs + display names (`lib/sftpFileUtils.ts:156-204,233-241`),
/// sorted alphabetically by display name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupportedLanguage {
    pub id: &'static str,
    pub name: &'static str,
    pub badge: &'static str,
}

pub const SUPPORTED_LANGUAGE_TABLE: &[SupportedLanguage] = &[
    SupportedLanguage { id: "batch", name: "Batch", badge: "BAT" },
    SupportedLanguage { id: "c", name: "C", badge: "C" },
    SupportedLanguage { id: "csharp", name: "C#", badge: "CS" },
    SupportedLanguage { id: "cpp", name: "C++", badge: "CPP" },
    SupportedLanguage { id: "css", name: "CSS", badge: "CSS" },
    SupportedLanguage { id: "dart", name: "Dart", badge: "DART" },
    SupportedLanguage { id: "diff", name: "Diff", badge: "DIFF" },
    SupportedLanguage { id: "dockerfile", name: "Dockerfile", badge: "DOCK" },
    SupportedLanguage { id: "fsharp", name: "F#", badge: "FS" },
    SupportedLanguage { id: "go", name: "Go", badge: "GO" },
    SupportedLanguage { id: "graphql", name: "GraphQL", badge: "GQL" },
    SupportedLanguage { id: "html", name: "HTML", badge: "HTML" },
    SupportedLanguage { id: "ini", name: "INI", badge: "INI" },
    SupportedLanguage { id: "java", name: "Java", badge: "JAVA" },
    SupportedLanguage { id: "javascript", name: "JavaScript", badge: "JS" },
    SupportedLanguage { id: "json", name: "JSON", badge: "JSON" },
    SupportedLanguage { id: "jsonc", name: "JSON with Comments", badge: "JSONC" },
    SupportedLanguage { id: "json5", name: "JSON5", badge: "JSON5" },
    SupportedLanguage { id: "kotlin", name: "Kotlin", badge: "KT" },
    SupportedLanguage { id: "less", name: "Less", badge: "LESS" },
    SupportedLanguage { id: "lua", name: "Lua", badge: "LUA" },
    SupportedLanguage { id: "makefile", name: "Makefile", badge: "MAKE" },
    SupportedLanguage { id: "markdown", name: "Markdown", badge: "MD" },
    SupportedLanguage { id: "nginx", name: "Nginx", badge: "CONF" },
    SupportedLanguage { id: "perl", name: "Perl", badge: "PL" },
    SupportedLanguage { id: "php", name: "PHP", badge: "PHP" },
    SupportedLanguage { id: "plaintext", name: "Plain Text", badge: "TXT" },
    SupportedLanguage { id: "powershell", name: "PowerShell", badge: "PS1" },
    SupportedLanguage { id: "python", name: "Python", badge: "PY" },
    SupportedLanguage { id: "r", name: "R", badge: "R" },
    SupportedLanguage { id: "ruby", name: "Ruby", badge: "RB" },
    SupportedLanguage { id: "rust", name: "Rust", badge: "RS" },
    SupportedLanguage { id: "sass", name: "Sass", badge: "SASS" },
    SupportedLanguage { id: "scss", name: "SCSS", badge: "SCSS" },
    SupportedLanguage { id: "shell", name: "Shell", badge: "SH" },
    SupportedLanguage { id: "sql", name: "SQL", badge: "SQL" },
    SupportedLanguage { id: "svelte", name: "Svelte", badge: "SVLT" },
    SupportedLanguage { id: "swift", name: "Swift", badge: "SWIFT" },
    SupportedLanguage { id: "toml", name: "TOML", badge: "TOML" },
    SupportedLanguage { id: "typescript", name: "TypeScript", badge: "TS" },
    SupportedLanguage { id: "vb", name: "Visual Basic", badge: "VB" },
    SupportedLanguage { id: "vue", name: "Vue", badge: "VUE" },
    SupportedLanguage { id: "xml", name: "XML", badge: "XML" },
    SupportedLanguage { id: "yaml", name: "YAML", badge: "YML" },
];

/// Return all supported languages sorted alphabetically by display name
/// (`lib/sftpFileUtils.ts:233-241`).
pub fn get_supported_languages() -> Vec<SupportedLanguage> {
    let mut langs: Vec<SupportedLanguage> = SUPPORTED_LANGUAGE_TABLE.to_vec();
    langs.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    langs
}

/// Get the file extension from a filename (`lib/sftpFileUtils.ts:115-121`).
/// For files without extension or dotfiles like `.git`, returns `"file"`.
pub fn get_file_extension(file_name: &str) -> String {
    match file_name.rfind('.') {
        None | Some(0) => "file".to_string(),
        Some(idx) => file_name[idx + 1..].to_lowercase(),
    }
}

/// True when the filename has a real extension (e.g. `foo.txt`), not a dot-only
/// name like `.git` (`lib/sftpFileUtils.ts:124-126`).
pub fn has_file_extension(file_name: &str) -> bool {
    file_name.rfind('.').is_some_and(|idx| idx > 0)
}

/// Check if a file is definitely a binary file based on its extension
/// (`lib/sftpFileUtils.ts:132-135`).
pub fn is_known_binary_file(file_name: &str) -> bool {
    let ext = get_file_extension(file_name);
    BINARY_EXTENSIONS.contains(&ext.as_str())
}

/// Check if a filename should use `FileCode` icon in `EditorWindowTabBar`
/// (`components/editor/EditorWindowTabBar.tsx:7,55`).
pub fn is_code_file_name(file_name: &str) -> bool {
    let Some(idx) = file_name.rfind('.') else {
        return false;
    };
    let ext = file_name[idx + 1..].to_ascii_lowercase();
    CODE_EXTENSIONS.contains(&ext.as_str())
}

/// Check whether a normalized POSIX path matches the official Nginx path rules
/// (`lib/sftpFileUtils.ts:145-149`):
/// - basename is `nginx.conf` (case-insensitive)
/// - `(?:^|/)nginx/(?:conf/)?(?:conf\.d|snippets)/.+\.conf$` (case-insensitive)
/// - `(?:^|/)nginx/(?:conf/)?sites-(?:available|enabled)/[^/]+$` (case-insensitive)
fn is_nginx_config_path(normalized_path: &str, base_name: &str) -> bool {
    if base_name.eq_ignore_ascii_case("nginx.conf") {
        return true;
    }
    let lower = normalized_path.to_ascii_lowercase();
    for (start, _) in lower.match_indices("nginx/") {
        if start != 0 && lower.as_bytes()[start - 1] != b'/' {
            continue;
        }
        let rest = &lower[start + "nginx/".len()..];
        let rest = rest.strip_prefix("conf/").unwrap_or(rest);
        let Some((dir, tail)) = rest.split_once('/') else { continue };
        match dir {
            // The .+ in the reference grammar spans path separators but
            // excludes JavaScript line terminators. A nested .conf is valid.
            "conf.d" | "snippets" if tail.strip_suffix(".conf").is_some_and(|stem| {
                !stem.is_empty() && !stem.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
            }) => return true,
            "sites-available" | "sites-enabled" if !tail.is_empty() && !tail.contains('/') => {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// Get canonical language ID for syntax highlighting from full path or filename
/// (`lib/sftpFileUtils.ts:140-151`).
/// Generic `.conf` files resolve to `"ini"`; only Nginx filename/path context infers `"nginx"`.
pub fn get_language_id(file_name_or_path: &str) -> &'static str {
    let path = file_name_or_path.replace('\\', "/");
    let base_name = path
        .rfind('/')
        .map(|i| &path[i + 1..])
        .unwrap_or(path.as_str());

    if is_nginx_config_path(&path, base_name) {
        return "nginx";
    }

    // The released editor maps extensions only, including .dockerfile and
    // .makefile. Extensionless build files can still be highlighted manually.
    let ext = get_file_extension(base_name);
    for &(k, v) in EXTENSION_TO_LANGUAGE {
        if k == ext.as_str() {
            return v;
        }
    }
    "plaintext"
}

/// Get user-friendly display name for a language ID (`lib/sftpFileUtils.ts:156-204`).
pub fn get_language_name(language_id: &str) -> String {
    for entry in SUPPORTED_LANGUAGE_TABLE {
        if entry.id == language_id {
            return entry.name.to_string();
        }
    }
    if language_id.is_empty() {
        return "Plain Text".to_string();
    }
    let mut chars = language_id.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
        None => "Plain Text".to_string(),
    }
}

/// Look up canonical language ID from either a canonical ID or display name.
pub fn resolve_language_id(id_or_name: &str) -> &'static str {
    let trimmed = id_or_name.trim();
    if trimmed.is_empty() {
        return "plaintext";
    }
    for entry in SUPPORTED_LANGUAGE_TABLE {
        if entry.id.eq_ignore_ascii_case(trimmed) || entry.name.eq_ignore_ascii_case(trimmed) {
            return entry.id;
        }
    }
    if trimmed.eq_ignore_ascii_case("INI / Env") {
        return "ini";
    }
    "plaintext"
}

/// Look up short badge for a language ID.
pub fn language_badge_for_id(language_id: &str) -> &'static str {
    for entry in SUPPORTED_LANGUAGE_TABLE {
        if entry.id == language_id {
            return entry.badge;
        }
    }
    "TXT"
}

/// An explicit rule takes precedence, even on files excluded from the
/// built-in fallback. The application path comes from the native picker.
pub(crate) fn saved_file_opener<'a>(
    file: &str,
    extras: &'a std::collections::BTreeMap<String, serde_json::Value>,
) -> Option<&'a str> {
    let extension = get_file_extension(file);
    if let Some(rule) = extras.get("fileAssociations").and_then(|rules| rules.as_array())
        .and_then(|rules| {
            // Settings used to save ".yaml", while the open dialog always saved "yaml".
            // Prefer the canonical key if both are present in a migrated profile.
            rules.iter().find(|rule| rule["extension"].as_str() == Some(&extension))
                .or_else(|| rules.iter().find(|rule| rule["extension"].as_str()
                    .is_some_and(|key| key.trim_start_matches('.').eq_ignore_ascii_case(&extension))))
        })
    {
        return rule["opener"].as_str();
    }
    let prefs = extras.get("sftpExtras")?;
    match prefs["defaultOpener"].as_str()? {
        "Built-in Editor" if !is_known_binary_file(file) => Some("builtin-editor"),
        "System Application" => prefs["defaultAppPath"].as_str()
            .filter(|path| std::path::Path::new(path).is_absolute()),
        _ => None,
    }
}

/// Official `languageIdToMonaco` mapping (`components/editor/TextEditorPane.tsx:41-89`).
pub fn language_id_to_monaco(lang_id: &str) -> &'static str {
    match lang_id {
        "javascript" => "javascript",
        "typescript" => "typescript",
        "python" => "python",
        "shell" => "shell",
        "batch" => "bat",
        "powershell" => "powershell",
        "c" => "c",
        "cpp" => "cpp",
        "java" => "java",
        "kotlin" => "kotlin",
        "go" => "go",
        "rust" => "rust",
        "ruby" => "ruby",
        "php" => "php",
        "perl" => "perl",
        "lua" => "lua",
        "r" => "r",
        "swift" => "swift",
        "dart" => "dart",
        "csharp" => "csharp",
        "fsharp" => "fsharp",
        "vb" => "vb",
        "html" => "html",
        "css" => "css",
        "scss" => "scss",
        "sass" => "sass",
        "less" => "less",
        "json" => "json",
        "jsonc" => "json",
        "json5" => "json",
        "xml" => "xml",
        "yaml" => "yaml",
        "toml" => "ini",
        "ini" => "ini",
        "nginx" => "nginx",
        "sql" => "sql",
        "graphql" => "graphql",
        "markdown" => "markdown",
        "plaintext" => "plaintext",
        "vue" => "html",
        "svelte" => "html",
        "dockerfile" => "dockerfile",
        "makefile" => "makefile",
        "diff" => "diff",
        _ => "plaintext",
    }
}

/// Map canonical language ID (or legacy display name) to the highlighter slug used by
/// `gpui-component` Tree-sitter + our custom `"nginx"` / `"ini"` highlighters.
pub fn language_id_to_gpui_slug(lang_id_or_name: &str) -> &'static str {
    let id = resolve_language_id(lang_id_or_name);
    match id {
        "rust" => "rust",
        "typescript" => "typescript",
        "javascript" => "javascript",
        "python" => "python",
        "go" => "go",
        "shell" => "bash",
        "yaml" => "yaml",
        "toml" => "toml",
        "json" | "jsonc" | "json5" => "json",
        "html" | "vue" => "html",
        "svelte" => "svelte",
        "css" => "css",
        "c" => "c",
        "cpp" => "cpp",
        "csharp" => "csharp",
        "java" => "java",
        "kotlin" => "kotlin",
        "ruby" => "ruby",
        "php" => "php",
        "lua" => "lua",
        "swift" => "swift",
        "graphql" => "graphql",
        "markdown" => "markdown",
        "sql" => "sql",
        "makefile" => "make",
        "diff" => "diff",
        "nginx" => "nginx",
        "ini" => "ini",
        "batch" | "powershell" | "dockerfile" | "perl" | "r" | "dart" | "fsharp" | "vb"
        | "xml" | "scss" | "sass" | "less" => id,
        _ => "text",
    }
}

/// POSIX-style path normalization (`application/state/editorTabStore.ts:9-12`):
/// collapses duplicate `/` and `/./` segments, strips trailing `/` except root `"/"`,
/// and intentionally preserves `..` segments.
pub fn normalize_posix_path(path: &str) -> String {
    let mut collapsed = String::with_capacity(path.len());
    let mut prev_slash = false;
    for ch in path.chars() {
        if ch == '/' {
            if !prev_slash {
                collapsed.push('/');
                prev_slash = true;
            }
        } else {
            collapsed.push(ch);
            prev_slash = false;
        }
    }

    // Remove `/./` or trailing `/.` segments while preserving `..`
    let mut cleaned = String::with_capacity(collapsed.len());
    let bytes = collapsed.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'.' {
            let at_end = i + 2 == bytes.len();
            let followed_by_slash = i + 2 < bytes.len() && bytes[i + 2] == b'/';
            if at_end || followed_by_slash {
                i += 2;
                continue;
            }
        }
        let ch = collapsed[i..].chars().next().unwrap();
        cleaned.push(ch);
        i += ch.len_utf8();
    }

    if cleaned.is_empty() && collapsed.starts_with('/') {
        return "/".to_string();
    }
    if cleaned.len() > 1 && cleaned.ends_with('/') {
        cleaned.pop();
    }
    cleaned
}

// ---------------------------------------------------------------------------
// FileOpenerDialog types & association store (`lib/sftpFileUtils.ts:211-228`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FileOpenerType {
    BuiltinEditor,
    SystemApp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemAppInfo {
    pub path: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAssociation {
    pub extension: String,
    pub opener_type: FileOpenerType,
    pub system_app: Option<SystemAppInfo>,
}

/// Persisted per-extension default opener store (`useSftpFileAssociations` parity).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAssociationStore {
    associations: HashMap<String, FileAssociation>,
}

impl FileAssociationStore {
    pub fn get_opener_for_file(&self, file_name: &str) -> Option<&FileAssociation> {
        let ext = get_file_extension(file_name);
        self.associations.get(&ext)
    }

    pub fn set_opener_for_extension(
        &mut self,
        extension: impl Into<String>,
        opener_type: FileOpenerType,
        system_app: Option<SystemAppInfo>,
    ) {
        let ext = extension.into().trim_start_matches('.').to_ascii_lowercase();
        let key = if ext.is_empty() { "file".to_string() } else { ext };
        self.associations.insert(
            key.clone(),
            FileAssociation {
                extension: key,
                opener_type,
                system_app: if opener_type == FileOpenerType::SystemApp {
                    system_app
                } else {
                    None
                },
            },
        );
    }

    pub fn remove_extension(&mut self, extension: &str) -> Option<FileAssociation> {
        let key = extension.trim_start_matches('.').to_ascii_lowercase();
        self.associations.remove(&key)
    }

    pub fn all(&self) -> Vec<&FileAssociation> {
        let mut list: Vec<&FileAssociation> = self.associations.values().collect();
        list.sort_by(|a, b| a.extension.cmp(&b.extension));
        list
    }
}

// ---------------------------------------------------------------------------
// Hotkey & Command-W close-tab matching (`TextEditorPane.tsx:188-207`,
// `windowCommandClose.ts:12-28`, `TextEditorPane.test.tsx:61-83`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorHotkeyScheme {
    Mac,
    Pc,
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorKeyBinding {
    pub id: String,
    pub action: String,
    pub mac: String,
    pub pc: String,
    pub extra_of: Option<String>,
}

impl Default for EditorKeyBinding {
    fn default() -> Self {
        Self {
            id: "close-tab".to_string(),
            action: "closeTab".to_string(),
            mac: "⌘ + W".to_string(),
            pc: "Ctrl + W".to_string(),
            extra_of: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyChord {
    pub key: &'static str,
    pub meta: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

/// Match a normalized keyboard chord against a Netcatty binding string like
/// `"⌘ + W"`, `"Ctrl + W"`, `"Ctrl + Shift + W"`, `"⌘ + E"`.
pub fn matches_editor_key_binding(chord: KeyChord, binding: &str, is_mac: bool) -> bool {
    let trimmed = binding.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut req_meta = false;
    let mut req_ctrl = false;
    let mut req_alt = false;
    let mut req_shift = false;
    let mut req_key: Option<String> = None;

    for raw_part in trimmed.split('+') {
        let part = raw_part.trim();
        if part.is_empty() {
            continue;
        }
        match part {
            "⌘" | "Cmd" | "CMD" | "Meta" | "Command" => req_meta = true,
            "⌃" | "Ctrl" | "CTRL" | "Control" => req_ctrl = true,
            "⌥" | "Alt" | "ALT" | "Option" => req_alt = true,
            "⇧" | "Shift" | "SHIFT" => req_shift = true,
            "Mod" | "CtrlOrCmd" => {
                if is_mac {
                    req_meta = true;
                } else {
                    req_ctrl = true;
                }
            }
            other => req_key = Some(other.to_ascii_lowercase()),
        }
    }

    let Some(expected_key) = req_key else {
        return false;
    };

    chord.key.eq_ignore_ascii_case(&expected_key)
        && chord.meta == req_meta
        && chord.ctrl == req_ctrl
        && chord.alt == req_alt
        && chord.shift == req_shift
}

/// `isPrimaryModifierWBinding` (`application/state/windowCommandClose.ts:12-28`).
pub fn is_primary_modifier_w_binding(binding: Option<&str>, is_mac: bool) -> bool {
    let Some(b) = binding else {
        return false;
    };
    let chord = KeyChord {
        key: "w",
        meta: is_mac,
        ctrl: !is_mac,
        alt: false,
        shift: false,
    };
    matches_editor_key_binding(chord, b, is_mac)
}

/// `isTextEditorCommandWEnabled` (`components/editor/TextEditorPane.tsx:188-207`).
pub fn is_text_editor_command_w_enabled(
    hotkey_scheme: EditorHotkeyScheme,
    close_tab_bindings: &[EditorKeyBinding],
    is_mac: bool,
) -> bool {
    if hotkey_scheme == EditorHotkeyScheme::Disabled {
        return false;
    }
    close_tab_bindings.iter().any(|binding| {
        if binding.action != "closeTab" {
            return false;
        }
        let spec = match hotkey_scheme {
            EditorHotkeyScheme::Mac => binding.mac.as_str(),
            EditorHotkeyScheme::Pc => binding.pc.as_str(),
            EditorHotkeyScheme::Disabled => return false,
        };
        is_primary_modifier_w_binding(Some(spec), is_mac)
    })
}

// ---------------------------------------------------------------------------
// TextEditorTabView layout style (`components/editor/TextEditorTabView.tsx:36-47`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct TextEditorTabShellStyle {
    pub pointer_events_none: bool,
    pub hidden: bool,
    pub z_index: usize,
    pub left_px: f32,
    pub animate_left_transition: bool,
}

pub fn get_text_editor_tab_shell_style(
    is_visible: bool,
    host_tree_layout_width: f32,
    animate_layout: bool,
) -> TextEditorTabShellStyle {
    TextEditorTabShellStyle {
        pointer_events_none: !is_visible,
        hidden: !is_visible,
        z_index: 20,
        left_px: host_tree_layout_width,
        animate_left_transition: animate_layout,
    }
}

// ---------------------------------------------------------------------------
// Disposable editor-scoped action registry (`TextEditorPane.tsx:128-174`,
// `TextEditorPane.shortcuts.test.ts:122-262`)
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct TextEditorActionConfig {
    pub id: String,
    pub label: String,
    pub keybinding: u32,
    pub run: Rc<dyn Fn()>,
}

#[derive(Default)]
pub struct TextEditorActionRegistry {
    entries: Vec<(String, String, u32, Rc<dyn Fn()>)>,
}

impl TextEditorActionRegistry {
    pub fn register(&mut self, editor_id: &str, config: TextEditorActionConfig) -> (String, String) {
        debug_assert!(!config.label.trim().is_empty());
        let unique_id = format!("{editor_id}:{}", config.id);
        self.entries.push((
            editor_id.to_string(),
            unique_id.clone(),
            config.keybinding,
            config.run,
        ));
        (editor_id.to_string(), unique_id)
    }

    pub fn unregister(&mut self, unique_id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|(_, uid, _, _)| uid != unique_id);
        self.entries.len() != before
    }

    pub fn dispose_editor(&mut self, editor_id: &str) -> usize {
        let before = self.entries.len();
        self.entries.retain(|(eid, _, _, _)| eid != editor_id);
        before - self.entries.len()
    }

    /// Resolve and invoke the action bound to `(focused_editor_id, keybinding)`.
    /// Returns `true` if handled; hidden or unfocused editors never match.
    pub fn press(&self, focused_editor_id: Option<&str>, keybinding: u32) -> bool {
        let Some(eid) = focused_editor_id else {
            return false;
        };
        if let Some((_, _, _, cb)) = self
            .entries
            .iter()
            .find(|(e, _, kb, _)| e == eid && *kb == keybinding)
        {
            cb();
            true
        } else {
            false
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Multicursor spread paste (`infrastructure/monaco/monacoClipboardPaste.ts:23-37`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditorPasteRange {
    pub start_line: usize,
    pub start_col: usize,
    pub end_line: usize,
    pub end_col: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorPasteEdit {
    pub range: EditorPasteRange,
    pub text: String,
}

/// Match Monaco's default `multicursorPaste: 'spread'` behavior:
/// when cursor count equals clipboard line count, distribute one line per cursor.
pub fn build_monaco_paste_edits(
    text: &str,
    selections: &[EditorPasteRange],
) -> Vec<EditorPasteEdit> {
    if selections.is_empty() {
        return Vec::new();
    }
    let lines = netcatty_editor_core::line_ops::clipboard_lines(text, selections.len());
    selections
        .iter()
        .enumerate()
        .map(|(idx, &range)| EditorPasteEdit {
            range,
            text: lines.as_ref().map_or(text, |lines| lines[idx]).to_owned(),
        })
        .collect()
}
