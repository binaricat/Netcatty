//! Electron uses the platform file type first, then useFileUpload's extension table.
use std::path::Path;

pub(super) fn for_path(path: &Path) -> String {
    // The original also recognizes extensionless names such as Dockerfile and .env.
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let extension = name.rsplit('.').next().unwrap_or(name).to_ascii_lowercase();
    #[cfg(target_os = "macos")]
    if let Some(mime) = mac_file_type(path, &extension) {
        return mime;
    }
    let fallback = match extension.as_str() {
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "json" | "jsonc" => "application/json",
        "jsonl" => "application/jsonl",
        "xml" => "application/xml",
        "toml" => "application/toml",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "md" | "markdown" => "text/markdown",
        "tex" => "text/x-tex",
        "rst" => "text/x-rst",
        "pdf" => "application/pdf",
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "py" | "rb" | "rs" | "go" | "java" | "c"
        | "h" | "cpp" | "hpp" | "cs" | "swift" | "kt" | "scala" | "php" | "pl" | "sh" | "bash"
        | "zsh" | "fish" | "ps1" | "bat" | "cmd" | "sql" | "r" | "lua" | "dart" | "scss"
        | "sass" | "less" | "vue" | "svelte" | "yaml" | "yml" | "ini" | "cfg" | "conf" | "env"
        | "txt" | "log" | "dockerfile" => "text/plain",
        _ => mime_guess::from_path(path)
            .first_raw()
            .unwrap_or("application/octet-stream"),
    };
    fallback.into()
}

#[cfg(target_os = "macos")]
fn mac_file_type(path: &Path, extension: &str) -> Option<String> {
    // Without an actual suffix Chromium leaves File.type empty, even if the
    // extensionless filename happens to name a recognized file type.
    path.extension()?;
    match extension {
        "xml" => Some("text/xml".into()),
        "sh" => Some("text/x-sh".into()),
        _ => objc2_uniform_type_identifiers::UTType::typeWithFilenameExtension(
            &objc2_foundation::NSString::from_str(extension),
        )?
        .preferredMIMEType()
        .map(|mime| mime.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_types_preserve_text_and_platform_specific_file_types() {
        for (name, mime) in [
            ("资料.RST", "text/x-rst"),
            ("paper.tex", "text/x-tex"),
            ("Dockerfile", "text/plain"),
            (".env", "text/plain"),
            ("unknown.random_fixture", "application/octet-stream"),
            ("image.png", "image/png"),
            ("file.PDF", "application/pdf"),
        ] {
            assert_eq!(for_path(Path::new(name)), mime, "{name}");
        }
        #[cfg(target_os = "macos")]
        for (name, mime) in [
            ("index.js", "text/javascript"),
            ("notes.yaml", "application/x-yaml"),
            ("library.ts", "text/plain"),
            ("script.sh", "text/x-sh"),
            ("data.xml", "text/xml"),
        ] {
            assert_eq!(for_path(Path::new(name)), mime, "{name}");
        }
    }

    // The original Electron file input and useFileUpload converter were run
    // together on macOS. Capture the selected files including rejected media.
    #[cfg(target_os = "macos")]
    #[test]
    fn electron_file_input_matches_native_uploads_for_all_original_fallback_types() {
        use super::super::ChatFile;
        let dir = tempfile::tempdir().unwrap();
        for (expected,names) in [
            (Some("text/javascript"), "fixture.js fixture.mjs"),
            (Some("text/plain"), "fixture.cjs fixture.jsx fixture.ts fixture.tsx fixture.rs fixture.go fixture.java fixture.c fixture.h fixture.cpp fixture.hpp fixture.cs fixture.swift fixture.kt fixture.scala fixture.bash fixture.zsh fixture.fish fixture.ps1 fixture.bat fixture.cmd fixture.sql fixture.r fixture.lua fixture.dart fixture.scss fixture.sass fixture.less fixture.vue fixture.svelte fixture.ini fixture.cfg fixture.conf fixture.env fixture.txt fixture.log fixture.dockerfile Dockerfile .env"),
            (Some("text/x-python-script"), "fixture.py"),
            (Some("text/x-ruby-script"), "fixture.rb"),
            (Some("text/php"), "fixture.php"),
            (Some("text/x-perl-script"), "fixture.pl"),
            (Some("text/x-sh"), "fixture.sh"),
            (Some("text/html"), "fixture.html fixture.htm"),
            (Some("text/css"), "fixture.css"),
            (Some("application/x-yaml"), "fixture.yaml fixture.yml"),
            (Some("application/json"), "fixture.json fixture.jsonc"),
            (Some("application/jsonl"), "fixture.jsonl"),
            (Some("text/xml"), "fixture.xml"),
            (Some("application/toml"), "fixture.toml"),
            (Some("text/csv"), "fixture.csv"),
            (Some("text/tab-separated-values"), "fixture.tsv"),
            (Some("text/markdown"), "fixture.md fixture.markdown"),
            (Some("text/x-tex"), "fixture.tex"),
            (Some("text/x-rst"), "fixture.rst 读取.RST"),
            (Some("application/pdf"), "fixture.pdf"),
            (Some("application/octet-stream"), "Makefile unusual.opaque"),
            (Some("image/png"), "image.png"),
            (Some("image/jpeg"), "image.jpeg"),
            (Some("image/svg+xml"), "image.svg"),
            (Some("image/heic"), "image.heic"),
            (Some("image/avif"), "image.avif"),
            (None, "audio.mp3 video.mp4"),
        ] {
            for filename in names.split_whitespace() {
                let path=dir.path().join(filename);
                std::fs::write(&path,b"synthetic type fixture").unwrap();
                let upload=ChatFile::load(path.clone(),false).unwrap();
                assert_eq!(upload.as_ref().map(|u|u.file.media_type.as_str()),expected,"{filename}");
                if let Some(upload)=upload {
                    assert_eq!(upload.path.as_ref(),Some(&path));
                    assert_eq!(upload.file.filename,filename);
                    assert_eq!(upload.file.base64_data,"c3ludGhldGljIHR5cGUgZml4dHVyZQ==");
                }
            }
        }
    }

    #[test]
    fn oversized_attachment_is_rejected_before_reading() {
        use super::super::ChatFile;
        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("huge.bin");
        let file = std::fs::File::create(&big).unwrap();
        file.set_len(20 * 1024 * 1024 + 1).unwrap();
        drop(file);
        let err = ChatFile::load(big, false).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("20 MB"), "{err}");
    }
}
