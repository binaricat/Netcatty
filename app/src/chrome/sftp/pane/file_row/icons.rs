//! SftpFileRow and SftpPaneTreeNode share the extension palette, but
//! inherit different foreground colors for unclassified files and folders.
use super::*;

const CYAN_500: u32 = 0x00b8db;
const YELLOW_500: u32 = 0xf0b100;

pub(super) fn entry_icon(
    entry: &SftpFileEntry,
    tree: bool,
    expanded: bool,
    highlighted: bool,
    tokens: &NetcattyTokens,
) -> (IconName, Hsla) {
    if entry.is_navigable_dir() {
        if tree {
            let icon = if expanded {
                IconName::FolderOpen
            } else {
                IconName::Folder
            };
            return (icon, rgb(YELLOW_500).into());
        }
        let color = if highlighted {
            tokens.accent_foreground
        } else {
            tokens.primary
        };
        return (IconName::Folder, color);
    }
    if entry.kind == SftpEntryKind::Symlink {
        return (IconName::ExternalLink, rgb(CYAN_500).into());
    }

    let inherited = if highlighted {
        tokens.accent_foreground
    } else if tree {
        tokens.foreground
    } else {
        tokens.muted_foreground
    };
    let fallback = (IconName::FileCode, inherited);
    let Some((_, suffix)) = entry.name.rsplit_once('.') else {
        return fallback;
    };
    // Electron components/sftp/utils.ts uses the last extension, even on
    // dotfiles. Looking up an icon is independent of extraction support.
    // Values are the Tailwind 4 theme colors converted from OKLCH to sRGB.
    let (icon, color) = match suffix.to_ascii_lowercase().as_str() {
        "doc" | "docx" | "rtf" | "odt" => (IconName::FileText, 0x2b7fff),
        "xls" | "xlsx" | "csv" | "ods" => (IconName::FileSpreadsheet, 0x00c950),
        "ppt" | "pptx" | "odp" => (IconName::FileType, 0xff6900),
        "pdf" => (IconName::FileText, 0xfb2c36),
        "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" => (IconName::FileCode, YELLOW_500),
        "py" | "pyc" | "pyw" => (IconName::FileCode, 0x51a2ff),
        "sh" | "bash" | "zsh" | "fish" | "bat" | "cmd" | "ps1" => (IconName::Terminal, 0x05df72),
        "c" | "cpp" | "h" | "hpp" | "cc" | "cxx" => (IconName::FileCode, 0x155dfc),
        "java" | "class" | "jar" => (IconName::FileCode, 0xf54900),
        "go" => (IconName::FileCode, CYAN_500),
        "rs" | "xml" | "xsl" | "xslt" => (IconName::FileCode, 0xff8904),
        "rb" => (IconName::FileCode, 0xff6467),
        "php" => (IconName::FileCode, 0xad46ff),
        "html" | "htm" | "xhtml" => (IconName::Globe, 0xff6900),
        "css" | "scss" | "sass" | "less" => (IconName::FileCode, 0x2b7fff),
        "vue" | "svelte" => (IconName::FileCode, 0x00c950),
        "json" | "json5" => (IconName::FileCode, 0xd08700),
        "yml" | "yaml" => (IconName::Settings, 0xfb64b6),
        "toml" | "ini" | "conf" | "cfg" | "config" => (IconName::Settings, 0x99a1af),
        "env" => (IconName::Lock, YELLOW_500),
        "sql" | "sqlite" | "db" => (IconName::Database, 0x51a2ff),
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "svg" | "ico" | "tiff" | "tif"
        | "heic" | "heif" | "avif" => (IconName::FileImage, 0xc27aff),
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "3gp" | "mpeg" | "mpg" => {
            (IconName::FilePlay, 0xf6339a)
        }
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "wma" | "opus" | "aiff" => {
            (IconName::FileHeadphone, 0x05df72)
        }
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "tgz" | "tbz2" | "lz" | "lzma"
        | "cab" | "iso" | "dmg" => (IconName::FileArchive, 0xfe9a00),
        "exe" | "msi" | "app" | "deb" | "rpm" | "apk" | "ipa" => (IconName::File, 0xff6467),
        "dll" | "so" | "dylib" => (IconName::File, 0x6a7282),
        "pem" | "crt" | "cer" | "key" | "pub" | "ppk" => (IconName::Key, 0xfdc700),
        "md" | "markdown" | "mdx" => (IconName::FileText, 0x99a1af),
        "txt" | "log" | "text" => return (IconName::FileText, tokens.muted_foreground),
        _ => return fallback,
    };
    (icon, rgb(color).into())
}

#[cfg(test)]
mod tests;
