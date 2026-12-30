//! Local-only Git observation for the Compose Bar. All paths come from the PTY process.
use crate::types::LocalCwdGitInfo;
use std::{collections::HashSet, path::Path, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command};

async fn git(cwd: &str, args: &[&str], limit: usize) -> Option<(i32, Vec<u8>)> {
    let mut cmd = Command::new("git");
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("GIT_") {
            cmd.env_remove(k);
        }
    }
    let paths = std::env::var_os("PATH").unwrap_or_default();
    let paths =
        std::env::join_paths(std::env::split_paths(&paths).filter(|p| p.is_absolute())).ok()?;
    cmd.current_dir(cwd)
        .env(
            "PATH",
            if paths.is_empty() {
                "/usr/bin:/bin".into()
            } else {
                paths
            },
        )
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    let mut proc = cmd.spawn().ok()?;
    let mut output = proc.stdout.take()?.take(limit as u64 + 1);
    tokio::time::timeout(Duration::from_secs(2), async move {
        let mut bytes = Vec::new();
        output.read_to_end(&mut bytes).await.ok()?;
        if bytes.len() > limit {
            return None;
        }
        Some((proc.wait().await.ok()?.code()?, bytes))
    })
    .await
    .ok()?
}

async fn git_line(cwd: &str, args: &[&str]) -> Option<String> {
    let (code, bytes) = git(cwd, args, 16384).await?;
    if code != 0 {
        return None;
    }
    let line = String::from_utf8(bytes).ok()?;
    Some(line.strip_suffix('\n').unwrap_or(&line).to_owned())
}

fn parse_stats(numstat: &[u8], others: &[u8]) -> Option<(usize, usize, usize)> {
    let mut records = numstat.split(|&c| c == 0).peekable();
    let mut paths = HashSet::new();
    let (mut files, mut added, mut deleted) = (0, 0usize, 0usize);
    let number = |v: &[u8]| {
        if v == b"-" {
            Some(0)
        } else {
            std::str::from_utf8(v).ok()?.parse::<usize>().ok()
        }
    };
    while let Some(record) = records.next() {
        if record.is_empty() {
            break;
        }
        let mut parts = record.splitn(3, |&c| c == b'\t');
        added = added.checked_add(number(parts.next()?)?)?;
        deleted = deleted.checked_add(number(parts.next()?)?)?;
        let mut path = parts.next()?;
        if path.is_empty() {
            if records.next()?.is_empty() {
                return None;
            }
            path = records.next()?;
            if path.is_empty() {
                return None;
            }
        }
        paths.insert(path);
        files += 1;
    }
    files += others
        .split(|&c| c == 0)
        .filter(|v| !v.is_empty() && !paths.contains(*v))
        .count();
    Some((files, added, deleted))
}

async fn summary(root: &str) -> Option<(usize, usize, usize)> {
    let baseline = match git_line(root, &["rev-parse", "--verify", "--quiet", "HEAD"]).await {
        Some(id) => id,
        None => git_line(root, &["hash-object", "-t", "tree", "/dev/null"]).await?,
    };
    if !matches!(baseline.len(), 40 | 64) || !baseline.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let (code, keys) = git(
        root,
        &[
            "config",
            "--null",
            "--name-only",
            "--get-regexp",
            r"^filter\..*\.(clean|process|required)$",
        ],
        16384,
    )
    .await?;
    if code != 0 && code != 1 {
        return None;
    }
    let mut overrides = vec![];
    for k in std::str::from_utf8(&keys)
        .ok()?
        .split('\0')
        .filter(|k| !k.is_empty())
    {
        if k.contains('=') {
            return None;
        }
        overrides.push(format!(
            "{k}={}",
            if k.ends_with(".required") {
                "false"
            } else {
                ""
            }
        ));
    }
    let mut args = vec![
        "-c",
        "core.fsmonitor=false",
        "-c",
        "diff.autoRefreshIndex=false",
    ];
    for conf in &overrides {
        args.extend(["-c", conf.as_str()]);
    }
    args.extend([
        "diff",
        "--numstat",
        "-z",
        "--no-ext-diff",
        "--no-textconv",
        "--no-relative",
        "--no-color",
        "--ignore-submodules=dirty",
        "--find-renames=50%",
        "-l200",
        &baseline,
        "--",
    ]);
    let (stat, others) = tokio::join!(
        git(root, &args, 4 << 20),
        git(
            root,
            &[
                "-c",
                "core.fsmonitor=false",
                "ls-files",
                "--others",
                "--exclude-standard",
                "-z",
                "--"
            ],
            4 << 20
        )
    );
    let (0, stat) = stat? else { return None };
    let (0, others) = others? else { return None };
    parse_stats(&stat, &others)
}

pub async fn probe_git_changes(cwd: &str, expected_root: &str) -> Option<(usize, usize, usize)> {
    let root = git_line(cwd, &["rev-parse", "--show-toplevel"]).await?;
    if root != expected_root { return None; }
    summary(&root).await
}

async fn local_branches(root: &str) -> Option<Vec<String>> {
    let (0, data) = git(root, &["for-each-ref", "--sort=refname", "--format=%(refname:lstrip=2)", "refs/heads/"], 2 << 20).await? else { return None; };
    Some(String::from_utf8(data).ok()?.lines().map(str::to_owned).collect())
}

pub async fn probe_git_branches(cwd: &str, expected_root: &str) -> Option<Vec<String>> {
    let root = git_line(cwd, &["rev-parse", "--show-toplevel"]).await?;
    if root != expected_root { return None; }
    local_branches(&root).await
}

pub async fn probe_git_status(cwd: &str) -> LocalCwdGitInfo {
    probe_git_snapshot(cwd, true).await
}

pub async fn probe_git_snapshot(cwd: &str, include_details: bool) -> LocalCwdGitInfo {
    let mut result = LocalCwdGitInfo {
        cwd: Some(cwd.into()),
        ..Default::default()
    };
    let Some(root) = git_line(cwd, &["rev-parse", "--show-toplevel"]).await else {
        return result;
    };
    if !Path::new(&root).is_absolute() || root.chars().any(char::is_control) {
        return result;
    }
    result.git_branch = match git_line(&root, &["symbolic-ref", "--quiet", "HEAD"]).await {
        Some(r) => r.strip_prefix("refs/heads/").map(str::to_owned),
        None => { result.git_detached=true; git_line(&root, &["rev-parse", "--short", "HEAD"])
            .await
            .filter(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_hexdigit())) },
    };
    let (branches, counts) = tokio::join!(async {
        if include_details { local_branches(&root).await } else { None }
    }, async { if include_details { summary(&root).await } else { None } });
    if let Some(branches) = branches {
        result.branches_available = true;
        result.branches = branches;
    }
    result.worktree_root = Some(root);
    if let Some((files, added, deleted)) = counts {
        result.changes_available = true;
        result.changed_files = files;
        result.git_dirty = files > 0;
        result.additions = added;
        result.deletions = deleted;
    }
    result
}
