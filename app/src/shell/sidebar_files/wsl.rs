//! Map the Linux cwd of a local WSL session into the Windows filesystem used
//! by the file panel. Keep the original distribution name, never its picker id.
use super::Listing;
use crate::chrome::sftp::follow_cwd::resolve_terminal_cwd_for_sftp;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Wsl {
    root: Option<String>,
}

fn share_name(name: &str) -> bool {
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
        && !name.chars().any(char::is_control)
}

impl Wsl {
    pub(super) fn detect(
        windows: bool,
        protocol: &str,
        id: &str,
        program: &str,
        args: &[String],
        display_name: Option<&str>,
    ) -> Option<Self> {
        if !windows || protocol != "local" {
            return None;
        }
        let executable = program.rsplit(['/', '\\']).next().unwrap_or_default();
        let argument = args
            .iter()
            .position(|a| a == "-d")
            .and_then(|i| args.get(i + 1))
            .map(|a| a.trim())
            .filter(|a| !a.is_empty());
        if !(id.starts_with("wsl-")
            || program.starts_with("wsl-")
            || executable.eq_ignore_ascii_case("wsl")
            || executable.eq_ignore_ascii_case("wsl.exe")
            || argument.is_some())
        {
            return None;
        }
        let name = argument.or_else(|| {
            let (name, suffix) = display_name?.rsplit_once(' ')?;
            suffix.eq_ignore_ascii_case("(WSL)").then_some(name.trim())
        });
        let root = name
            .filter(|s| share_name(s))
            .map(|s| format!(r"\\wsl.localhost\{s}"));
        Some(Self { root })
    }

    fn map(&self, cwd: &str) -> Option<String> {
        if cwd.chars().any(char::is_control) {
            return None;
        }
        let path = cwd.replace('/', "\\");
        if let Some(unc) = path.strip_prefix(r"\\") {
            let (server, tail) = unc.split_once('\\')?;
            let share = tail.split('\\').next()?;
            return (share_name(server) && share_name(share)).then_some(path);
        }
        if matches!(path.as_bytes(), [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic()) {
            return Some(path);
        }
        if let Some(mount) = cwd.strip_prefix("/mnt/") {
            let (drive, rest) = mount.split_once('/').unwrap_or((mount, ""));
            if drive.len() == 1 && drive.as_bytes()[0].is_ascii_alphabetic() {
                return Some(format!(
                    "{}:\\{}",
                    drive.to_ascii_uppercase(),
                    rest.replace('/', "\\")
                ));
            }
        }
        let root = self.root.as_ref()?;
        match cwd {
            "/" => Some(root.clone()),
            _ if cwd.starts_with('/') => Some(format!("{root}{path}")),
            _ => None,
        }
    }

    pub(super) fn initial(&self, cwd: Option<&str>) -> Option<String> {
        cwd.and_then(|c| self.map(c)).or_else(|| self.root.clone())
    }

    fn follow(&self, cwd: &str, folder: &str) -> String {
        let linux = self
            .root
            .as_ref()
            .and_then(|root| folder.strip_prefix(root.as_str()))
            .filter(|tail| tail.starts_with('\\'))
            .map(|tail| tail.replace('\\', "/"));
        let expanded = resolve_terminal_cwd_for_sftp(cwd, None, linux.as_deref());
        self.map(&expanded).unwrap_or_default()
    }
}

impl Listing {
    pub(super) fn resolve_follow_path(&self, cwd: &str) -> String {
        match &self.wsl {
            Some(shell) => shell.follow(cwd, &self.folder),
            None => {
                resolve_terminal_cwd_for_sftp(cwd, self.home_dir.as_deref(), Some(&self.folder))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = r"\\wsl.localhost\Ubuntu-22.04";

    fn ubuntu() -> Wsl {
        Wsl::detect(
            true,
            "local",
            "wsl-ubuntu-22-04",
            "wsl.exe",
            &["-d".into(), " Ubuntu-22.04 ".into()],
            Some("Other (WSL)"),
        )
        .unwrap()
    }

    #[test]
    fn wsl_detection_requires_windows_and_a_local_launch() {
        let detect = |windows, proto: &str, command: &str| {
            Wsl::detect(windows, proto, "", command, &[], None)
        };
        for program in [
            "wsl",
            r"C:\Windows\System32\WSL.EXE",
            "wsl-ubuntu",
            "bin/wsl",
        ] {
            assert!(detect(true, "local", program).is_some());
            assert!(detect(false, "local", program).is_none());
            assert!(detect(true, "ssh", program).is_none());
        }
        for program in [
            "cmd.exe",
            "powershell.exe",
            "git-bash",
            "cygwin",
            "notwsl.exe",
        ] {
            assert!(detect(true, "local", program).is_none());
        }
        assert!(
            Wsl::detect(true, "local", "", "", &["-d".into(), "Debian".into()], None).is_some()
        );
    }

    #[test]
    fn wsl_distribution_preserves_real_name_and_rejects_invalid_shares() {
        assert_eq!(ubuntu().root.as_deref(), Some(ROOT));
        let slug = |name| Wsl::detect(true, "local", "wsl-ubuntu-22-04", "", &[], name).unwrap();
        assert_eq!(slug(None).initial(Some("/etc")), None);
        assert_eq!(slug(Some("Ubuntu")).initial(None), None);
        assert_eq!(
            slug(Some("Ubuntu-22.04 (wSl)")).initial(None).as_deref(),
            Some(ROOT)
        );
        for bad in [
            ".",
            "..",
            "bad/name",
            r"bad\name",
            "a:b",
            "bad?",
            "trailing.",
            "a\0b",
        ] {
            let shell = Wsl::detect(
                true,
                "local",
                "",
                "wsl",
                &["-d".into(), bad.into()],
                Some("Other (WSL)"),
            )
            .unwrap();
            assert_eq!(shell.initial(Some("/etc")), None);
        }
    }

    #[test]
    fn wsl_maps_drive_mounts_unc_and_linux_directories() {
        let unknown = Wsl { root: None };
        for (cwd, expected) in [
            ("/mnt/c", "C:\\"),
            ("/mnt/c/", "C:\\"),
            ("/mnt/D/dev/test", r"D:\dev\test"),
            ("D:/dev/test", r"D:\dev\test"),
            (
                "//wsl.localhost/Ubuntu-22.04/home",
                r"\\wsl.localhost\Ubuntu-22.04\home",
            ),
            (r"\\wsl$\Ubuntu\etc", r"\\wsl$\Ubuntu\etc"),
        ] {
            assert_eq!(unknown.map(cwd).as_deref(), Some(expected));
        }
        for cwd in [
            "",
            "~",
            "~/src",
            "relative",
            "/home",
            r"\\server",
            r"\\.\pipe",
        ] {
            assert_eq!(unknown.map(cwd), None);
        }
        assert_eq!(ubuntu().map("/mnt/cat"), Some(format!(r"{ROOT}\mnt\cat")));
        assert_eq!(
            ubuntu().map("/home/dir "),
            Some(format!(r"{ROOT}\home\dir "))
        );
    }

    #[test]
    fn wsl_initial_falls_back_to_root_but_live_follow_requires_a_known_home_for_tilde() {
        for cwd in [None, Some(""), Some("~"), Some("~/src"), Some("/")] {
            assert_eq!(ubuntu().initial(cwd).as_deref(), Some(ROOT));
        }
        assert_eq!(
            ubuntu().initial(Some("/mnt/c/src")).as_deref(),
            Some(r"C:\src")
        );
        assert_eq!(
            ubuntu().follow("~/src", &format!(r"{ROOT}\home\alice\old")),
            format!(r"{ROOT}\home\alice\src")
        );
        assert_eq!(
            ubuntu().follow("~", &format!(r"{ROOT}-other\home\alice")),
            ""
        );
        assert_eq!(ubuntu().follow("/mnt/e/work", ROOT), r"E:\work");
    }
}
