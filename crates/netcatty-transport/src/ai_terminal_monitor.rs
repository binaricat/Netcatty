use super::shell_grant::{split_shell_command_segments, tokenize_shell_command};

fn after_options<'a>(mut args: &'a [String], valued: &[&str]) -> &'a [String] {
    while let Some((option, rest)) = args.split_first() {
        if !option.starts_with('-') {
            break;
        }
        args = rest;
        if option == "--" {
            break;
        }
        if valued.contains(&option.as_str()) && !args.is_empty() {
            args = &args[1..];
        }
    }
    args
}

fn monitors(mut args: &[String]) -> bool {
    for _ in 0..8 {
        let Some((command, rest)) = args.split_first() else {
            return false;
        };
        args = match command.to_ascii_lowercase().as_str() {
            "sudo" => after_options(
                rest,
                &[
                    "-u",
                    "--user",
                    "-g",
                    "--group",
                    "-h",
                    "--host",
                    "-p",
                    "--prompt",
                    "-C",
                    "--close-from",
                    "-R",
                    "--chroot",
                    "-D",
                    "--chdir",
                    "-T",
                    "--command-timeout",
                    "-r",
                    "--role",
                    "-t",
                    "--type",
                ],
            ),
            "env" => {
                let rest = after_options(
                    rest,
                    &["-u", "--unset", "-C", "--chdir", "-S", "--split-string"],
                );
                &rest[rest.iter().take_while(|s| s.contains('=')).count()..]
            }
            "stdbuf" => after_options(rest, &["-i", "--input", "-o", "--output", "-e", "--error"]),
            "timeout" => after_options(rest, &["-k", "--kill-after", "-s", "--signal"])
                .get(1..)
                .unwrap_or_default(),
            _ => break,
        };
    }
    let Some((command, rest)) = args.split_first() else {
        return false;
    };
    let flags = match command.to_ascii_lowercase().as_str() {
        "watch" => return true,
        "tail" | "journalctl" => rest,
        "kubectl" | "docker" => {
            let logs = if command.eq_ignore_ascii_case("docker") {
                let sub = after_options(
                    rest,
                    &[
                        "--config",
                        "-c",
                        "--context",
                        "-H",
                        "--host",
                        "-l",
                        "--log-level",
                    ],
                );
                if sub
                    .first()
                    .is_some_and(|s| s.eq_ignore_ascii_case("compose"))
                {
                    after_options(
                        &sub[1..],
                        &[
                            "-f",
                            "--file",
                            "-p",
                            "--project-name",
                            "--profile",
                            "--project-directory",
                            "--env-file",
                            "--parallel",
                            "--progress",
                            "--ansi",
                        ],
                    )
                } else {
                    sub
                }
            } else {
                after_options(
                    rest,
                    &[
                        "-n",
                        "--namespace",
                        "--context",
                        "--kubeconfig",
                        "--cluster",
                        "--user",
                        "--request-timeout",
                        "-s",
                        "--server",
                        "--token",
                        "--as",
                        "--as-group",
                        "--cache-dir",
                        "--certificate-authority",
                        "--client-certificate",
                        "--client-key",
                        "--tls-server-name",
                    ],
                )
            };
            if !logs.first().is_some_and(|s| s.eq_ignore_ascii_case("logs")) {
                return false;
            }
            &logs[1..]
        }
        _ => return false,
    };
    flags.iter().any(|s| {
        s.split('=')
            .next()
            .is_some_and(|v| v.eq_ignore_ascii_case("--follow"))
            || (s.starts_with('-') && !s.starts_with("--") && s.contains(['f', 'F']))
    })
}

pub fn is_terminal_monitor(command: &str) -> bool {
    split_shell_command_segments(command)
        .iter()
        .any(|s| monitors(&tokenize_shell_command(s)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_only_monitor_subcommands() {
        for cmd in [
            "tail -F file",
            "echo start; timeout 9 env LANG=C sudo -u demo journalctl -f",
            "kubectl -n dev logs --follow=true",
            "docker --context demo compose -f a logs -f",
            "watch date",
        ] {
            assert!(is_terminal_monitor(cmd), "{cmd}");
        }
        for cmd in [
            "echo 'tail -f file'",
            "tail -n 2 file",
            "docker compose -f a logs",
            "kubectl get -f item",
        ] {
            assert!(!is_terminal_monitor(cmd), "{cmd}");
        }
    }
}
