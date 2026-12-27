use super::live::LogFormat;
use std::path::{Path, PathBuf};

impl LogFormat {
    pub fn from_preference(value: &str) -> Self {
        match value {
            "raw" | "ANSI raw (.ans)" => Self::Raw,
            "html" | "HTML (.html)" => Self::Html,
            _ => Self::Text,
        }
    }

    pub fn preference(self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::Text => "txt",
            Self::Html => "html",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Raw => "log",
            Self::Text => "txt",
            Self::Html => "html",
        }
    }

    pub fn selected_path(self, mut chosen: PathBuf) -> PathBuf {
        let extension = self.extension();
        if !chosen
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        {
            chosen.as_mut_os_string().push(".");
            chosen.as_mut_os_string().push(extension);
        }
        chosen
    }
}

/// The system save dialog only confirmed the exact path it returned.
pub fn needs_overwrite_prompt(chosen: &Path, target: &Path, exists: bool) -> bool {
    exists && target != chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_labels_and_storage_keys_are_not_file_extensions() {
        for (label, key, extension, format) in [
            ("Plain text (.log)", "txt", "txt", LogFormat::Text),
            ("ANSI raw (.ans)", "raw", "log", LogFormat::Raw),
            ("HTML (.html)", "html", "html", LogFormat::Html),
        ] {
            assert_eq!(LogFormat::from_preference(label), format);
            assert_eq!(LogFormat::from_preference(key), format);
            assert_eq!(format.preference(), key);
            assert_eq!(format.extension(), extension);
        }
        assert_eq!(LogFormat::from_preference("bogus"), LogFormat::Text);
    }

    #[test]
    fn only_an_existing_appended_path_needs_another_confirmation() {
        for (name, expected, prompt) in [
            ("日志/录制", "日志/录制.txt", true),
            ("capture.log", "capture.log.txt", true),
            ("capture.TxT", "capture.TxT", false),
            (".txt", ".txt.txt", true),
        ] {
            let chosen = Path::new(name);
            let target = LogFormat::Text.selected_path(chosen.to_owned());
            assert_eq!(target, Path::new(expected));
            assert_eq!(needs_overwrite_prompt(chosen, &target, true), prompt);
            assert!(!needs_overwrite_prompt(chosen, &target, false));
        }
    }
}
