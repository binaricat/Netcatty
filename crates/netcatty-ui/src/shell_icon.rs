//! Official local-session artwork from lib/useDiscoveredShells and shellDiscovery.cjs.
use gpui_kit::component::ThemeMode;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, ObjectFit, div, img, px, rgb, svg};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShellIcon {
    path: &'static str,
    monochrome: bool,
}

impl ShellIcon {
    pub fn named(id: &str) -> Option<Self> {
        let path = match id {
            "bash" => "shells/bash.svg",
            "cmd" => "shells/cmd.svg",
            "cygwin" => "shells/cygwin.svg",
            "fish" => "shells/fish.svg",
            "git-bash" => "shells/git-bash.svg",
            "nushell" => "shells/nushell.svg",
            "powershell" => "shells/powershell.svg",
            "pwsh" => "shells/pwsh.svg",
            "terminal" => "shells/terminal.svg",
            "zsh" => "shells/zsh.svg",
            "ubuntu" => "distro/ubuntu.svg",
            "debian" => "distro/debian.svg",
            "kali" => "distro/kali.svg",
            "alpine" => "distro/alpine.svg",
            "opensuse" => "distro/opensuse.svg",
            "fedora" => "distro/fedora.svg",
            "arch" => "distro/arch.svg",
            "oracle" => "distro/oracle.svg",
            "linux" => "distro/linux.svg",
            _ => return None,
        };
        Some(Self {
            path,
            monochrome: path.starts_with("distro/"),
        })
    }
    pub fn for_program(program: &str, args: &[String]) -> Self {
        let lower = program.trim().replace('\\', "/").to_ascii_lowercase();
        let base = lower
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .trim_end_matches(".exe");
        let id = match base {
            "wsl" => {
                let name = args
                    .windows(2)
                    .find(|p| matches!(p[0].as_str(), "-d" | "--distribution"))
                    .map(|p| p[1].to_ascii_lowercase())
                    .unwrap_or_default();
                [
                    "ubuntu", "debian", "kali", "alpine", "opensuse", "fedora", "arch", "oracle",
                ]
                .into_iter()
                .find(|d| name.contains(d))
                .unwrap_or(if name.contains("suse") {
                    "opensuse"
                } else {
                    "linux"
                })
            }
            "bash" if lower.contains("/git/") => "git-bash",
            "bash" if lower.contains("cygwin") => "cygwin",
            "bash" | "zsh" | "fish" | "powershell" | "cmd" | "pwsh" => base,
            "nu" => "nushell",
            "git-bash" => "git-bash",
            _ => "terminal",
        };
        Self::named(id).expect("known local shell icon")
    }
    fn tint(self, mode: ThemeMode) -> Option<u32> {
        self.monochrome.then_some(match mode {
            ThemeMode::Dark => 0xffffff,
            ThemeMode::Light => 0x000000,
        })
    }
    pub fn render_sized(self, mode: ThemeMode, edge: f32) -> AnyElement {
        let artwork = if let Some(color) = self.tint(mode) {
            svg()
                .path(self.path)
                .size_full()
                .text_color(rgb(color))
                .into_any_element()
        } else {
            img(self.path)
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        };
        div()
            .debug_selector(move || format!("shell-icon-{}", self.path))
            .size(px(edge))
            .flex_shrink_0()
            .child(artwork)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_artwork_retains_its_original_colors() {
        for (program, expected) in [
            (r"C:\Git\bin\BASH.EXE", "shells/git-bash.svg"),
            (r"C:\cygwin64\bin\bash.exe", "shells/cygwin.svg"),
            ("/bin/bash", "shells/bash.svg"),
            ("nu", "shells/nushell.svg"),
            ("custom", "shells/terminal.svg"),
        ] {
            let icon = ShellIcon::for_program(program, &[]);
            assert_eq!(icon.path, expected);
            assert_eq!(icon.tint(ThemeMode::Dark), None);
            assert_eq!(icon.tint(ThemeMode::Light), None);
        }
        assert!(ShellIcon::named("custom").is_none());
    }

    #[test]
    fn wsl_distribution_masks_follow_the_resolved_theme() {
        for (flag, name, expected) in [
            ("-d", "Ubuntu-24.04", "distro/ubuntu.svg"),
            ("--distribution", "SUSE", "distro/opensuse.svg"),
            ("-d", "Custom", "distro/linux.svg"),
        ] {
            let icon = ShellIcon::for_program("WSL.exe", &[flag.into(), name.into()]);
            assert_eq!(icon.path, expected);
            assert_eq!(icon.tint(ThemeMode::Light), Some(0));
            assert_eq!(icon.tint(ThemeMode::Dark), Some(0xffffff));
        }
    }
}
