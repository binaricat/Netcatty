use super::*;


// ===========================================================================
// Pure Helpers: Container Runtime & Kubectl (`containerRuntime.shared.cjs`)
// ===========================================================================

pub fn build_runtime_command(runtime: ContainerRuntime, args: &str) -> String {
    format!("{} {}", runtime.binary(), args).trim().to_string()
}

/// Line-anchored marker check (`(?:^|\r?\n)NAME=1(?:\r?\n|$)`).
pub fn has_line_anchored_flag(text: &str, name: &str) -> bool {
    let expected = format!("{name}=1");
    text.lines().any(|line| line.trim_end_matches('\r') == expected)
}

pub fn parse_runtime_probe(stdout: &str) -> RuntimeProbeResult {
    RuntimeProbeResult {
        docker: has_line_anchored_flag(stdout, "__NC_DOCKER__"),
        podman: has_line_anchored_flag(stdout, "__NC_PODMAN__"),
        nerdctl: has_line_anchored_flag(stdout, "__NC_NERDCTL__"),
        kubernetes: has_line_anchored_flag(stdout, "__NC_KUBECTL__"),
    }
}

pub fn sources_from_capabilities(caps: Option<&ExtendedSystemCapabilities>) -> Vec<ContainerSource> {
    let Some(c) = caps else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if c.has_docker {
        out.push(ContainerSource::Docker);
    }
    if c.has_podman {
        out.push(ContainerSource::Podman);
    }
    if c.has_nerdctl {
        out.push(ContainerSource::Nerdctl);
    }
    if c.has_kubectl {
        out.push(ContainerSource::Kubernetes);
    }
    out
}

pub fn sources_from_probe(probe: &RuntimeProbeResult) -> Vec<ContainerSource> {
    let mut out = Vec::new();
    if probe.docker {
        out.push(ContainerSource::Docker);
    }
    if probe.podman {
        out.push(ContainerSource::Podman);
    }
    if probe.nerdctl {
        out.push(ContainerSource::Nerdctl);
    }
    if probe.kubernetes {
        out.push(ContainerSource::Kubernetes);
    }
    out
}

pub fn pick_container_source(
    detected: &[ContainerSource],
    current: Option<ContainerSource>,
    remembered: Option<ContainerSource>,
) -> Option<ContainerSource> {
    let available: Vec<ContainerSource> = ContainerSource::ORDER
        .iter()
        .copied()
        .filter(|id| detected.contains(id))
        .collect();
    if let Some(cur) = current {
        if available.contains(&cur) {
            return Some(cur);
        }
    }
    if let Some(rem) = remembered {
        if available.contains(&rem) {
            return Some(rem);
        }
    }
    available.first().copied()
}

pub fn remembered_container_source(
    preference: Option<&ContainerRuntimePreference>,
    detected: &[ContainerSource],
) -> Option<ContainerSource> {
    let pref = preference?;
    let source = pref.source?;
    if source == ContainerSource::Kubernetes && !detected.contains(&ContainerSource::Kubernetes) {
        if let Some(engine) = pref.engine {
            return Some(engine.as_source());
        }
    }
    Some(source)
}

pub fn reconcile_container_source(
    detected: &[ContainerSource],
    current: Option<ContainerSource>,
    preference: Option<&ContainerRuntimePreference>,
) -> Option<ContainerSource> {
    let available: Vec<ContainerSource> = ContainerSource::ORDER
        .iter()
        .copied()
        .filter(|id| detected.contains(id))
        .collect();
    let preferred = remembered_container_source(preference, &available);
    if let Some(p) = preferred {
        if available.contains(&p) {
            return Some(p);
        }
    }
    pick_container_source(&available, current, preferred)
}

pub fn is_automatic_runtime_fallback(
    preference: Option<&ContainerRuntimePreference>,
    source: ContainerSource,
    detected: &[ContainerSource],
) -> bool {
    let Some(pref) = preference else {
        return false;
    };
    let Some(pref_source) = pref.source else {
        return false;
    };
    if pref_source == source || detected.contains(&pref_source) {
        return false;
    }
    let automatic = pick_container_source(
        detected,
        None,
        remembered_container_source(Some(pref), detected),
    );
    automatic == Some(source)
}

pub fn first_container_runtime(detected: &[ContainerSource]) -> Option<ContainerRuntime> {
    ContainerRuntime::ALL
        .iter()
        .copied()
        .find(|rt| detected.contains(&rt.as_source()))
}

pub(super) fn socket_needles(runtime: ContainerRuntime) -> &'static [&'static str] {
    match runtime {
        ContainerRuntime::Podman => &["podman.sock", "/run/podman", "podman daemon"],
        ContainerRuntime::Nerdctl => &["containerd.sock", "/run/containerd"],
        ContainerRuntime::Docker => &[
            "docker daemon",
            "docker.sock",
            "/var/run/docker.sock",
            "connect to the docker daemon",
        ],
    }
}

pub fn is_runtime_socket_permission_error(
    runtime: ContainerRuntime,
    result: &BridgeExecResult,
) -> bool {
    let text = format!(
        "{}\n{}\n{}",
        result.stderr,
        result.stdout,
        result.error.as_deref().unwrap_or("")
    )
    .to_ascii_lowercase();
    if !text.contains("permission denied") {
        return false;
    }
    socket_needles(runtime)
        .iter()
        .any(|needle| text.contains(needle))
}

pub(super) fn socket_case_patterns(runtime: ContainerRuntime) -> &'static [&'static str] {
    match runtime {
        ContainerRuntime::Podman => &[
            "*permission\\ denied*podman.sock*",
            "*podman.sock*permission\\ denied*",
            "*permission\\ denied*/run/podman*",
            "*/run/podman*permission\\ denied*",
            "*permission\\ denied*podman\\ daemon*",
            "*podman\\ daemon*permission\\ denied*",
        ],
        ContainerRuntime::Nerdctl => &[
            "*permission\\ denied*containerd.sock*",
            "*containerd.sock*permission\\ denied*",
            "*permission\\ denied*/run/containerd*",
            "*/run/containerd*permission\\ denied*",
        ],
        ContainerRuntime::Docker => &[
            "*permission\\ denied*docker\\ daemon*",
            "*docker\\ daemon*permission\\ denied*",
            "*permission\\ denied*docker.sock*",
            "*docker.sock*permission\\ denied*",
            "*permission\\ denied*/var/run/docker.sock*",
            "*/var/run/docker.sock*permission\\ denied*",
            "*permission\\ denied*connect\\ to\\ the\\ docker\\ daemon*",
            "*connect\\ to\\ the\\ docker\\ daemon*permission\\ denied*",
        ],
    }
}

pub(super) fn container_interactive_args(container_id: &str, shell: PopupShell) -> String {
    if shell == PopupShell::Cmd {
        format!(
            "exec -it {container_id} sh -c \"command -v bash >/dev/null 2>&1 && exec bash || exec sh\""
        )
    } else {
        format!(
            "exec -it {container_id} sh -c 'command -v bash >/dev/null 2>&1 && exec bash || exec sh'"
        )
    }
}

pub fn build_container_command_with_sudo_fallback(
    runtime: ContainerRuntime,
    container_id: &str,
    cli_args: &str,
    shell: PopupShell,
) -> String {
    let bin = runtime.binary();
    let plain_command = format!("{bin} {cli_args}");
    if shell == PopupShell::Powershell {
        return format!(
            "{}{bin} inspect {container_id} >$null; if ($LASTEXITCODE -eq 0) {{ {plain_command} }} else {{ exit $LASTEXITCODE }}",
            popup_history_prefix(shell)
        );
    }
    if shell == PopupShell::Cmd {
        return format!(
            "{}{bin} inspect {container_id} >nul && {plain_command}",
            popup_history_prefix(shell)
        );
    }
    let sudo_command = format!("sudo {plain_command}");
    let patterns = socket_case_patterns(runtime).join("|");
    let script = format!(
        "{CLEAR_STARTUP_OUTPUT} \
         _nc_rt_err=$({bin} inspect {container_id} 2>&1 >/dev/null); \
         _nc_rt_status=$?; \
         if [ \"$_nc_rt_status\" -eq 0 ]; then exec {plain_command}; fi; \
         _nc_rt_lc=$(printf '%s' \"$_nc_rt_err\" | tr '[:upper:]' '[:lower:]'); \
         case \"$_nc_rt_lc\" in \
         {patterns}) exec {sudo_command} ;; \
         *) printf '%s\\n' \"$_nc_rt_err\" >&2; exit \"$_nc_rt_status\" ;; \
         esac"
    );
    format!("sh -c {}", sh_quote(&script))
}

pub fn build_container_exec_shell_command(
    runtime: ContainerRuntime,
    container_id: &str,
    shell: PopupShell,
) -> String {
    let safe_id = sanitize_docker_id(container_id);
    if safe_id.is_empty() {
        return "echo \"Invalid container id\"".to_string();
    }
    build_container_command_with_sudo_fallback(
        runtime,
        &safe_id,
        &container_interactive_args(&safe_id, shell),
        shell,
    )
}

pub fn build_container_logs_command(
    runtime: ContainerRuntime,
    container_id: &str,
    shell: PopupShell,
) -> String {
    let safe_id = sanitize_docker_id(container_id);
    if safe_id.is_empty() {
        return "echo \"Invalid container id\"".to_string();
    }
    build_container_command_with_sudo_fallback(
        runtime,
        &safe_id,
        &format!("logs -f --tail 200 {safe_id}"),
        shell,
    )
}

pub fn is_kubectl_forbidden_error(message: &str) -> bool {
    Regex::new(r"(?i)\bforbidden\b")
        .unwrap()
        .is_match(message)
}

pub fn is_kubectl_unreachable_error(message: &str) -> bool {
    if message.trim().is_empty() || is_kubectl_forbidden_error(message) {
        return false;
    }
    Regex::new(
        r"(?i)couldn'?t get current server api group list|could not get current server api group list|unable to connect to the server|connection refused|dial tcp|i/o timeout|no such host|network is unreachable|context deadline exceeded|tls handshake timeout",
    )
    .unwrap()
    .is_match(message)
}

pub fn is_nerdctl_unreachable_error(message: &str) -> bool {
    let text = message.to_ascii_lowercase();
    if text.trim().is_empty() {
        return false;
    }
    if text.contains("rootless containerd") || text.contains("xdg_runtime_dir") {
        return true;
    }
    if text.contains("cannot connect to the docker daemon") {
        return true;
    }
    if !text.contains("containerd") {
        return false;
    }
    Regex::new(r"not running|connection refused|no such file|cannot connect|failed to connect|unavailable")
        .unwrap()
        .is_match(&text)
}

pub fn pod_status_message_key(status: &str) -> Option<&'static str> {
    match status {
        "Running" => Some("systemManager.k8s.status.Running"),
        "Pending" => Some("systemManager.k8s.status.Pending"),
        "Completed" => Some("systemManager.k8s.status.Completed"),
        "Succeeded" => Some("systemManager.k8s.status.Succeeded"),
        "Failed" => Some("systemManager.k8s.status.Failed"),
        "Unknown" => Some("systemManager.k8s.status.Unknown"),
        "CrashLoopBackOff" => Some("systemManager.k8s.status.CrashLoopBackOff"),
        "ContainerCreating" => Some("systemManager.k8s.status.ContainerCreating"),
        "Evicted" => Some("systemManager.k8s.status.Evicted"),
        "Terminating" => Some("systemManager.k8s.status.Terminating"),
        "ImagePullBackOff" => Some("systemManager.k8s.status.ImagePullBackOff"),
        "ErrImagePull" => Some("systemManager.k8s.status.ErrImagePull"),
        "Error" => Some("systemManager.k8s.status.Error"),
        "OOMKilled" => Some("systemManager.k8s.status.OOMKilled"),
        _ => None,
    }
}

pub fn runtime_failure_message(
    error_code: &str,
    context: Option<&str>,
) -> Option<RuntimeFailureMessage> {
    match error_code {
        "nerdctlUnreachable" => Some(RuntimeFailureMessage {
            key: "systemManager.errors.nerdctlUnreachable".into(),
            context: None,
        }),
        "clusterUnreachable" => {
            let name = context.map(str::trim).unwrap_or("");
            if !name.is_empty() {
                Some(RuntimeFailureMessage {
                    key: "systemManager.errors.clusterUnreachable".into(),
                    context: Some(name.to_string()),
                })
            } else {
                Some(RuntimeFailureMessage {
                    key: "systemManager.errors.clusterUnreachableGeneric".into(),
                    context: None,
                })
            }
        }
        _ => None,
    }
}

pub(super) fn user_facing_runtime_failure(
    runtime: ContainerRuntime,
    result: &BridgeExecResult,
    fallback: &str,
) -> BridgeExecResult {
    let raw = result.command_error(fallback);
    if runtime == ContainerRuntime::Nerdctl && is_nerdctl_unreachable_error(&raw) {
        tracing::error!(target: "netcatty::nerdctl", "{raw}");
        return BridgeExecResult {
            success: false,
            stdout: String::new(),
            stderr: String::new(),
            code: result.code,
            error: None,
            error_code: Some("nerdctlUnreachable".into()),
            pending: false,
        };
    }
    BridgeExecResult {
        success: false,
        stdout: String::new(),
        stderr: result.stderr.clone(),
        code: result.code,
        error: Some(raw),
        error_code: None,
        pending: false,
    }
}

pub fn kubectl_prefix(context: &str, namespace: Option<&str>, shell: PopupShell) -> Option<String> {
    if !is_safe_shell_arg(context, shell) {
        return None;
    }
    let mut parts = vec![
        "kubectl".to_string(),
        "--context".to_string(),
        quote_shell_arg(shell, context),
    ];
    if let Some(ns) = namespace.filter(|s| !s.is_empty()) {
        if !is_safe_shell_arg(ns, shell) {
            return None;
        }
        parts.push("-n".to_string());
        parts.push(quote_shell_arg(shell, ns));
    }
    Some(parts.join(" "))
}

pub fn optional_container_arg(container: Option<&str>, shell: PopupShell) -> Option<String> {
    let Some(c) = container.filter(|s| !s.is_empty()) else {
        return Some(String::new());
    };
    if !is_safe_shell_arg(c, shell) {
        return None;
    }
    Some(format!(" -c {}", quote_shell_arg(shell, c)))
}

pub(super) fn wrap_clear_and_exec(command: &str) -> String {
    format!("sh -c {}", sh_quote(&format!("{CLEAR_STARTUP_OUTPUT} exec {command}")))
}

pub(super) fn finish_kubectl_popup(shell: PopupShell, command: &str) -> String {
    if shell == PopupShell::Posix {
        wrap_clear_and_exec(command)
    } else {
        format!("{}{command}", popup_history_prefix(shell))
    }
}

pub(super) fn kubectl_container_shell_arg(shell: PopupShell) -> &'static str {
    if shell == PopupShell::Cmd {
        "sh -c \"command -v bash >/dev/null 2>&1 && exec bash || exec sh\""
    } else {
        "sh -c 'command -v bash >/dev/null 2>&1 && exec bash || exec sh'"
    }
}

pub const fn build_kubectl_contexts_command() -> &'static str {
    "kubectl config view -o json"
}

pub fn build_kubectl_namespaces_command(context: &str, shell: PopupShell) -> Option<String> {
    if !is_safe_shell_arg(context, shell) {
        return None;
    }
    Some(format!(
        "kubectl --context {} get namespaces -o json",
        quote_shell_arg(shell, context)
    ))
}

pub fn build_kubectl_pods_command(
    context: &str,
    namespace: Option<&str>,
    shell: PopupShell,
) -> Option<String> {
    let prefix = kubectl_prefix(context, namespace, shell)?;
    Some(format!("{prefix} get pods -o json"))
}

pub fn build_kubectl_delete_pod_command(
    context: &str,
    namespace: &str,
    pod: &str,
    shell: PopupShell,
) -> Option<String> {
    let prefix = kubectl_prefix(context, Some(namespace), shell)?;
    if !is_safe_shell_arg(pod, shell) {
        return None;
    }
    Some(format!(
        "{prefix} delete pod {} --wait=false",
        quote_shell_arg(shell, pod)
    ))
}

pub fn build_kubectl_exec_shell_command(
    context: &str,
    namespace: &str,
    pod: &str,
    container: Option<&str>,
    shell: PopupShell,
) -> String {
    let Some(prefix) = kubectl_prefix(context, Some(namespace), shell) else {
        return "echo \"Invalid context\"".to_string();
    };
    if !is_safe_shell_arg(pod, shell) {
        return "echo \"Invalid pod name\"".to_string();
    }
    let Some(c_arg) = optional_container_arg(container, shell) else {
        return "echo \"Invalid container name\"".to_string();
    };
    let cmd = format!(
        "{prefix} exec -it {}{} -- {}",
        quote_shell_arg(shell, pod),
        c_arg,
        kubectl_container_shell_arg(shell)
    );
    finish_kubectl_popup(shell, &cmd)
}

pub fn build_kubectl_logs_command(
    context: &str,
    namespace: &str,
    pod: &str,
    container: Option<&str>,
    shell: PopupShell,
) -> String {
    let Some(prefix) = kubectl_prefix(context, Some(namespace), shell) else {
        return "echo \"Invalid context\"".to_string();
    };
    if !is_safe_shell_arg(pod, shell) {
        return "echo \"Invalid pod name\"".to_string();
    }
    let Some(c_arg) = optional_container_arg(container, shell) else {
        return "echo \"Invalid container name\"".to_string();
    };
    let cmd = format!(
        "{prefix} logs -f --tail 200 {}{}",
        quote_shell_arg(shell, pod),
        c_arg
    );
    finish_kubectl_popup(shell, &cmd)
}

pub fn build_kubectl_describe_command(
    context: &str,
    namespace: &str,
    pod: &str,
    shell: PopupShell,
) -> String {
    let Some(prefix) = kubectl_prefix(context, Some(namespace), shell) else {
        return "echo \"Invalid context\"".to_string();
    };
    if !is_safe_shell_arg(pod, shell) {
        return "echo \"Invalid pod name\"".to_string();
    }
    let cmd = format!("{prefix} describe pod {}", quote_shell_arg(shell, pod));
    finish_kubectl_popup(shell, &cmd)
}

/// Resilient JSON extraction skipping leading `[WARN]` / `Warning:` banners.
pub fn parse_json_value(text: &str) -> Result<Value, String> {
    for (idx, ch) in text.char_indices() {
        if ch != '{' && ch != '[' {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<Value>(&text[idx..]) {
            return Ok(val);
        }
    }
    Err("Invalid JSON".to_string())
}

pub fn parse_kubeconfig_contexts(json_text: &str) -> Result<KubeContextsResult, String> {
    let parsed = parse_json_value(json_text)?;
    let current = parsed
        .get("current-context")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut contexts = Vec::new();
    if let Some(list) = parsed.get("contexts").and_then(Value::as_array) {
        for entry in list {
            let name = entry.get("name").and_then(Value::as_str).unwrap_or("");
            if name.is_empty() {
                continue;
            }
            let raw_ns = entry
                .get("context")
                .and_then(|c| c.get("namespace"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("default");
            contexts.push(KubeContextInfo {
                name: name.to_string(),
                namespace: raw_ns.to_string(),
                current: name == current,
            });
        }
    }
    Ok(KubeContextsResult { contexts, current })
}

pub fn parse_namespace_list(json_text: &str) -> Result<Vec<String>, String> {
    let parsed = parse_json_value(json_text)?;
    let mut names = Vec::new();
    if let Some(items) = parsed.get("items").and_then(Value::as_array) {
        for item in items {
            if let Some(name) = item
                .get("metadata")
                .and_then(|m| m.get("name"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                names.push(name.to_string());
            }
        }
    }
    Ok(names)
}

pub fn format_pod_age(iso: &str, now_ms: i64) -> String {
    let Ok(dt) = DateTime::parse_from_rfc3339(iso.trim()) else {
        return String::new();
    };
    let ts_ms = dt.timestamp_millis();
    let seconds = ((now_ms - ts_ms) / 1000).max(0);
    if seconds < 60 {
        return format!("{seconds}s");
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{minutes}m");
    }
    let hours = minutes / 60;
    if hours < 24 {
        return format!("{hours}h");
    }
    format!("{}d", hours / 24)
}

pub(super) fn pod_display_status(pod: &Value) -> String {
    if pod
        .pointer("/metadata/deletionTimestamp")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty())
    {
        return "Terminating".to_string();
    }
    let mut statuses: Vec<&Value> = Vec::new();
    if let Some(arr) = pod
        .pointer("/status/initContainerStatuses")
        .and_then(Value::as_array)
    {
        statuses.extend(arr.iter());
    }
    if let Some(arr) = pod
        .pointer("/status/containerStatuses")
        .and_then(Value::as_array)
    {
        statuses.extend(arr.iter());
    }
    for st in &statuses {
        if let Some(reason) = st
            .pointer("/state/waiting/reason")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            return reason.to_string();
        }
    }
    if let Some(pod_reason) = pod
        .pointer("/status/reason")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return pod_reason.to_string();
    }
    for st in &statuses {
        if let Some(reason) = st
            .pointer("/state/terminated/reason")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && *s != "Completed")
        {
            return reason.to_string();
        }
    }
    let phase = pod
        .pointer("/status/phase")
        .and_then(Value::as_str)
        .unwrap_or("Unknown");
    if phase == "Succeeded" {
        "Completed".to_string()
    } else {
        phase.to_string()
    }
}

pub(super) fn pod_container_names(pod: &Value) -> Vec<String> {
    let mut names = Vec::new();
    for path in [
        "/spec/containers",
        "/spec/initContainers",
        "/spec/ephemeralContainers",
    ] {
        if let Some(arr) = pod.pointer(path).and_then(Value::as_array) {
            for c in arr {
                if let Some(name) = c
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    if !names.iter().any(|n| n == name) {
                        names.push(name.to_string());
                    }
                }
            }
        }
    }
    names
}

pub(super) fn pod_shell_container_names(pod: &Value) -> Vec<String> {
    let mut running: Vec<String> = Vec::new();
    for path in [
        "/status/containerStatuses",
        "/status/initContainerStatuses",
        "/status/ephemeralContainerStatuses",
    ] {
        if let Some(arr) = pod.pointer(path).and_then(Value::as_array) {
            for st in arr {
                if st.pointer("/state/running").is_some_and(|v| !v.is_null()) {
                    if let Some(name) = st
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        if !running.iter().any(|n| n == name) {
                            running.push(name.to_string());
                        }
                    }
                }
            }
        }
    }
    let mut ordered: Vec<String> = pod_container_names(pod)
        .into_iter()
        .filter(|name| running.contains(name))
        .collect();
    for name in running {
        if !ordered.contains(&name) {
            ordered.push(name);
        }
    }
    ordered
}

pub(super) fn pod_restart_count(pod: &Value) -> u32 {
    let mut restarts: u32 = 0;
    for path in ["/status/containerStatuses", "/status/initContainerStatuses"] {
        if let Some(arr) = pod.pointer(path).and_then(Value::as_array) {
            for st in arr {
                if let Some(c) = st.get("restartCount").and_then(Value::as_u64) {
                    restarts = restarts.saturating_add(c as u32);
                }
            }
        }
    }
    restarts
}

pub(super) fn pod_ready_ratio(pod: &Value) -> String {
    let total = pod
        .pointer("/spec/containers")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0);
    let ready = pod
        .pointer("/status/containerStatuses")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|st| st.get("ready").and_then(Value::as_bool) == Some(true))
                .count()
        })
        .unwrap_or(0);
    format!("{ready}/{total}")
}

pub fn parse_kubectl_pod_list(
    json_text: &str,
    now_ms: i64,
) -> Result<Vec<RichKubectlPodInfo>, String> {
    let parsed = parse_json_value(json_text)?;
    let mut pods = Vec::new();
    if let Some(items) = parsed.get("items").and_then(Value::as_array) {
        for pod in items {
            let name = pod
                .pointer("/metadata/name")
                .and_then(Value::as_str)
                .unwrap_or("");
            if name.is_empty() {
                continue;
            }
            let namespace = pod
                .pointer("/metadata/namespace")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let created = pod
                .pointer("/metadata/creationTimestamp")
                .and_then(Value::as_str)
                .unwrap_or("");
            let node = pod
                .pointer("/spec/nodeName")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            pods.push(RichKubectlPodInfo {
                name: name.to_string(),
                namespace,
                status: pod_display_status(pod),
                ready: pod_ready_ratio(pod),
                restarts: pod_restart_count(pod),
                age: format_pod_age(created, now_ms),
                node,
                containers: pod_container_names(pod),
                shell_containers: pod_shell_container_names(pod),
            });
        }
    }
    Ok(pods)
}

// ===========================================================================
// Pure Parsers: Capabilities, Processes, Signals (`systemManagerBridge.cjs`)
// ===========================================================================

