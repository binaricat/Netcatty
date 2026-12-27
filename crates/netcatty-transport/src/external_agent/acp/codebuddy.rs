//! Only local, user-authored credentials. Imported agent JSON is not a
//! credential source. This intentionally does not implement Debug.
use std::path::{Path, PathBuf};

pub struct CodebuddyOptions {
    executable: PathBuf,
    env: Vec<(String, String)>,
}

impl CodebuddyOptions {
    pub fn local(executable: &Path, internet: &str, draft: &str) -> Result<Self, &'static str> {
        const INVALID: &str = "ai.codebuddy.invalid";
        if !executable.is_absolute() || !matches!(internet, "" | "internal" | "ioa") {
            return Err(INVALID);
        }
        let mut env = Vec::new();
        if !internet.is_empty() {
            env.push(("CODEBUDDY_INTERNET_ENVIRONMENT".into(), internet.to_owned()));
        }
        let mut token = None;
        for line in draft.lines().map(str::trim) {
            if line.starts_with('#') {
                continue;
            }
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match name.trim() {
                "" | "CODEBUDDY_CODE_PATH" | "CODEBUDDY_INTERNET_ENVIRONMENT" => continue,
                "CODEBUDDY_AUTH_TOKEN"
                    if value.len() <= 16384 && !value.chars().any(char::is_control) =>
                {
                    token = Some(value.to_owned())
                }
                // CODEBUDDY_API_KEY is SDK-only (codebuddyConfigEnv.ts).
                _ => return Err(INVALID),
            }
        }
        if let Some(value) = token {
            env.push(("CODEBUDDY_AUTH_TOKEN".into(), value));
        }
        Ok(Self {
            executable: executable.to_owned(),
            env,
        })
    }

    pub(super) fn bound_env(
        &self,
        command: &str,
        args: &[&str],
    ) -> Result<(&str, &[(String, String)]), String> {
        let invalid = "Invalid CodeBuddy executable or arguments";
        if args != ["--acp"]
            || !Path::new(command).is_absolute()
            || std::fs::canonicalize(command).ok().as_ref() != Some(&self.executable)
        {
            return Err(invalid.into());
        }
        Ok((self.executable.to_str().ok_or(invalid)?, &self.env))
    }
}
