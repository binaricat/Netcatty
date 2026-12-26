"use strict";

/**
 * Input field definitions keyed by capability id.
 * Single source for MCP, Catty, and CLI tool schemas.
 */
const TOOL_INPUT_FIELDS = Object.freeze({
  "terminal.execute": {
    sessionId: { type: "string", description: "The terminal session ID to execute on." },
    command: { type: "string", description: "The shell command to execute in the target session." },
  },
  "terminal.executeBulk": {
    command: { type: "string", description: "The shell command to execute on every target session." },
    sessionIds: {
      type: "string",
      description: "JSON array of 2-20 unique terminal session IDs, for example [\"s-1\",\"s-2\"]. Every ID must be connected and in scope, otherwise nothing is sent.",
    },
    tailLines: {
      type: "number",
      optional: true,
      description: "Keep only the last N lines of each distinct output (default 100, also used for 0; maximum 2000).",
    },
  },
  "terminal.start": {
    sessionId: { type: "string", description: "The terminal session ID to start a long-running command on." },
    command: { type: "string", description: "The command to start in the target session." },
  },
  "terminal.poll": {
    jobId: { type: "string", description: "The background job ID returned by terminal_start." },
    offset: { type: "number", optional: true, description: "Character offset from a previous poll (default 0)." },
  },
  "terminal.stop": {
    jobId: { type: "string", description: "The background job ID returned by terminal_start." },
  },
  "terminal.sendKeys": {
    sessionId: { type: "string", description: "The terminal session ID to send keys to." },
    actions: {
      type: "jsonArray",
      description: "Run in order: {type:\"type\",text}, {type:\"key\",key:\"Enter\"|\"Down\"|\"Ctrl+C\"…,repeat?}, {type:\"wait\",ms}. Max 32.",
    },
    waitFor: { type: "stringList", optional: true, description: "Return when any of these strings is on the cursor line or newly on screen." },
    quietMs: { type: "number", optional: true, description: "Or return when the screen is unchanged this long." },
    timeoutMs: { type: "number", optional: true, description: "Max wait for waitFor/quietMs (default 10000, max 30000)." },
    keyDelayMs: { type: "number", optional: true, description: "Pause between actions (serial default 20)." },
  },
  "terminal.startBulk": {
    command: { type: "string", description: "The long-running command to start on every target session." },
    sessionIds: {
      type: "string",
      description: "JSON array of 2-20 unique terminal session IDs, for example [\"s-1\",\"s-2\"]. Every ID must be connected and in scope, otherwise no job is started.",
    },
  },
  "terminal.pollBulk": {
    bulkId: { type: "string", optional: true, description: "The bulkId returned by terminal_start_bulk. Pass this or jobIds." },
    jobIds: { type: "string", optional: true, description: "JSON array of 1-20 background job IDs to poll instead of a bulkId." },
    offsets: {
      type: "string",
      optional: true,
      description: "JSON object mapping jobId to the nextOffset from a previous poll, for example {\"job-a\":5120} (default 0).",
    },
  },
  "terminal.stopBulk": {
    bulkId: { type: "string", optional: true, description: "The bulkId returned by terminal_start_bulk. Pass this or jobIds." },
    jobIds: { type: "string", optional: true, description: "JSON array of 1-20 background job IDs to stop instead of a bulkId." },
  },
  "session.environment": {},
  "session.reconnect": {
    sessionId: { type: "string", description: "An existing disconnected terminal session ID in the current granted scope." },
  },
  "session.recover": {
    sessionId: { type: "string", description: "The existing terminal session ID in the current granted scope. Recovery preserves this session and never replays commands." },
  },
  "session.close": {
    sessionId: { type: "string", description: "The session ID returned by host_open." },
  },
  "attachment.list": {},
  "attachment.read": {
    filePath: { type: "string", optional: true, description: "Exact local attachment path." },
    filename: { type: "string", optional: true, description: "Attachment filename from list_attachments." },
  },
  "sftp.list": {
    sessionId: { type: "string", description: "SFTP session ID." },
    path: { type: "string", description: "Remote directory path." },
  },
  "sftp.read": {
    sessionId: { type: "string", description: "SFTP session ID." },
    path: { type: "string", description: "Remote file path to read." },
  },
  "sftp.stat": {
    sessionId: { type: "string", description: "SFTP session ID." },
    path: { type: "string", description: "Remote path to stat." },
  },
  "sftp.home": {
    sessionId: { type: "string", description: "SFTP session ID." },
  },
  "sftp.write": {
    sessionId: { type: "string", description: "SFTP session ID." },
    path: { type: "string", description: "Remote file path to write." },
    content: { type: "string", description: "File content to write." },
  },
  "sftp.download": {
    sessionId: { type: "string", description: "SFTP session ID." },
    remotePath: { type: "string", description: "Remote file path to download." },
    localPath: { type: "string", description: "Local destination path." },
  },
  "sftp.upload": {
    sessionId: { type: "string", description: "SFTP session ID." },
    localPath: { type: "string", description: "Local file path to upload." },
    remotePath: { type: "string", description: "Remote destination path." },
  },
  "sftp.mkdir": {
    sessionId: { type: "string", description: "SFTP session ID." },
    path: { type: "string", description: "Remote directory path to create." },
  },
  "sftp.delete": {
    sessionId: { type: "string", description: "SFTP session ID." },
    path: { type: "string", description: "Remote file or directory path to delete." },
  },
  "sftp.rename": {
    sessionId: { type: "string", description: "SFTP session ID." },
    oldPath: { type: "string", description: "Current remote path." },
    newPath: { type: "string", description: "New remote path." },
  },
  "sftp.chmod": {
    sessionId: { type: "string", description: "SFTP session ID." },
    path: { type: "string", description: "Remote file path." },
    mode: { type: "string", description: "Octal permission mode (e.g. 755)." },
  },
  "vault.host.get": {
    hostId: { type: "string", description: "Vault host ID." },
  },
  "vault.host.list": {
    query: { type: "string", optional: true, description: "Optional case-insensitive search text. Every space-separated word must match the label, hostname, username, or tags. Does not search group." },
    group: { type: "string", optional: true, description: "Optional group path (e.g. prod). Includes subgroups: prod matches prod/web but not production. Case-sensitive." },
  },
  "vault.host.open": {
    hostId: { type: "string", description: "Vault host ID to open. Use vault_hosts_list / host_get to resolve id from label or hostname." },
    workspaceId: { type: "string", optional: true, description: "Target workspace ID. Omit to open into the invoking chat's bound workspace (workspace chat → that workspace; terminal chat → that terminal's workspace); unbound chats get a standalone tab. 'current' means the chat's bound workspace, or the active workspace when unbound. Applies to newly opened sessions; reused sessions retain their placement." },
    newTab: { type: "string", optional: true, description: "true or false. Force a brand-new tab even when a session for this host already exists. Default false — reuse the existing session." },
  },
  "vault.hosts.create": {
    hosts: {
      type: "string",
      description:
        "JSON array of host objects you extracted from the user's text. Each object: hostname (required; host/ip aliases accepted), label (name alias accepted), port, username, password, keyPath or keypath (local private-key file path), passphrase (saved passphrase for that key path), group, tags (array or comma-separated string), notes (Host Details remarks — NOT Vault sidebar Notes), protocol (ssh|telnet|local), os (linux|windows|macos).",
    },
    dryRun: {
      type: "string",
      optional: true,
      description: "Set to true to validate and preview without writing to the vault.",
    },
    skipDuplicates: {
      type: "string",
      optional: true,
      description: "Set to false to create even when a matching host already exists (default true).",
    },
  },
  "vault.host.update": {
    hostId: { type: "string", description: "Vault host ID from vault_hosts_list." },
    label: { type: "string", optional: true, description: "New display name." },
    name: { type: "string", optional: true, description: "Alias for label." },
    hostname: { type: "string", optional: true, description: "New hostname or IP address." },
    host: { type: "string", optional: true, description: "Alias for hostname." },
    ip: { type: "string", optional: true, description: "Alias for hostname." },
    port: { type: "number", optional: true, description: "New connection port (1-65535)." },
    username: { type: "string", optional: true, description: "New login username. Clears any reusable identity binding so this value takes effect." },
    password: { type: "string", optional: true, description: "New password without changing key-based login. Password identities are detached so the new value takes effect. Empty string clears it and blocks inherited saved passwords. Pair with keyPath set to an empty string to switch from key login to password login." },
    savePassword: { type: "string", optional: true, description: "Set to true or false to enable or disable saved passwords. Pass true when setting a new password after clearing one." },
    keyPath: { type: "string", optional: true, description: "Local private-key file path. Empty string clears and blocks an inherited path." },
    keypath: { type: "string", optional: true, description: "Alias for keyPath." },
    passphrase: { type: "string", optional: true, description: "Saved passphrase for the host's local private-key path. Empty string clears the saved passphrase." },
    group: { type: "string", optional: true, description: "New group path. Empty string moves the host to the root." },
    tags: { type: "string", optional: true, description: "JSON array or comma-separated tag names. Empty string clears tags." },
    notes: { type: "string", optional: true, description: "Host Details remarks. Empty string clears notes." },
    protocol: { type: "string", optional: true, description: "New protocol: ssh, telnet, local, or serial." },
    os: { type: "string", optional: true, description: "Operating system override: auto (default), linux, windows, macos, freebsd, or unknown. Use auto to use detected system information; network device mode is separate." },
    identityId: { type: "string", optional: true, description: "Reusable identity ID from vault_identities_list. Empty string detaches the identity." },
    jumpHostIds: { type: "string", optional: true, description: "JSON array of vault host IDs in jump order. Empty array clears the chain." },
    proxyProfileId: { type: "string", optional: true, description: "Reusable proxy ID from vault_proxy_profiles_list. Empty string removes it so the group or global default applies." },
    startupCommand: { type: "string", optional: true, description: "Command to run after connecting. Empty string clears it." },
    startupCommandRunMode: { type: "string", optional: true, description: "paste or lineDelay." },
    environmentVariables: { type: "string", optional: true, description: "JSON object or array of {name,value} entries. Empty object clears them." },
    moshEnabled: { type: "string", optional: true, description: "true or false." },
    moshServerPath: { type: "string", optional: true, description: "Optional mosh-server path." },
    etEnabled: { type: "string", optional: true, description: "true or false." },
    etPort: { type: "number", optional: true, description: "Eternal Terminal server port." },
    serialConfig: { type: "string", optional: true, description: "JSON object for serial connections: path, baudRate, and optional dataBits, stopBits, parity, flowControl, localEcho, lineMode, backspaceBehavior (default or ctrl-h), byteOrientedBackspace (boolean, default false; enable only for devices that delete bytes rather than characters). Existing backspaceBehavior and byteOrientedBackspace are preserved when omitted." },
  },
  "vault.host.delete": {
    hostId: { type: "string", description: "Vault host ID from vault_hosts_list." },
  },
  "vault.host.import": {
    format: {
      type: "string",
      description: "Import format: csv, putty, mobaxterm, securecrt, finalshell, ssh_config, or auto to detect from text.",
    },
    text: { type: "string", description: "Exported host data text to import." },
    dryRun: {
      type: "string",
      optional: true,
      description: "Set to true to parse and preview without writing to the vault.",
    },
    skipDuplicates: {
      type: "string",
      optional: true,
      description: "Set to false to import even when a matching host already exists (default true).",
    },
    fileName: {
      type: "string",
      optional: true,
      description: "Optional source file name (helps SecureCRT .ini parsing).",
    },
  },
  "vault.host.notes.get": {
    hostId: { type: "string", description: "Vault host ID." },
  },
  "vault.host.notes.set": {
    hostId: { type: "string", description: "Vault host ID." },
    notes: { type: "string", description: "Host metadata notes (Host Details — not Vault sidebar Notes)." },
  },
  "vault.note.list": {},
  "vault.note.get": {
    noteId: { type: "string", description: "Vault note ID from vault_notes_list." },
    offset: { type: "number", optional: true, description: "Zero-based UTF-16 offset; default 0. Continue with returned nextOffset." },
    maxChars: { type: "number", optional: true, description: "Maximum excerpt length in UTF-16 units, at least 2; default and hard cap 6000." },
    query: { type: "string", optional: true, description: "Optional case-sensitive literal search, 1-200 UTF-16 units. Returns an excerpt starting at the next match at/after offset; matchOffset=null means no match. Keep query when continuing search." },
    expectedUpdatedAt: { type: "number", optional: true, description: "Pass note.updatedAt from the first read on subsequent reads to detect changes; restart if it changed." },
  },
  "vault.note.create": {
    title: { type: "string", description: "Note title shown in Vault → Notes." },
    content: { type: "string", allowEmpty: true, description: "Markdown note body. An empty string creates an empty note." },
    group: { type: "string", optional: true, description: "Optional folder path (e.g. infra/prod)." },
    linkedHostIds: { type: "string", optional: true, description: "Optional JSON array of vault host IDs to link." },
    tags: { type: "string", optional: true, description: "Optional JSON array of tag strings." },
  },
  "vault.note.update": {
    noteId: { type: "string", description: "Vault note ID to update." },
    title: { type: "string", optional: true, description: "New title." },
    content: { type: "string", optional: true, allowEmpty: true, description: "New markdown body. An empty string clears the body." },
    group: { type: "string", optional: true, allowEmpty: true, description: "New folder path. An empty string clears the folder." },
    linkedHostIds: { type: "string", optional: true, description: "Optional JSON array of vault host IDs to link." },
    tags: { type: "string", optional: true, description: "Optional JSON array of tag strings." },
  },
  "vault.note.delete": {
    noteId: { type: "string", description: "Vault note ID to delete." },
  },
  "vault.note.import": {
    content: {
      type: "string",
      optional: true,
      allowEmpty: true,
      description: "Markdown body for a single document. An empty string is valid. Omit when documents is set.",
    },
    fileName: {
      type: "string",
      optional: true,
      description: "Source file name for a single document, such as runbook.md. Used when the body has no heading.",
    },
    title: {
      type: "string",
      optional: true,
      description: "Optional title override for a single document. Otherwise the first level-one heading or file name is used.",
    },
    documents: {
      type: "string",
      optional: true,
      description: "JSON array of {fileName, content, title?} for a batch import. Do not combine with content.",
    },
    group: { type: "string", optional: true, description: "Optional folder path applied to every imported note." },
  },
  "vault.identity.list": {},
  "vault.proxyProfile.list": {},
  "vault.group.list": {},
  "vault.group.create": {
    path: { type: "string", description: "New group path, for example prod/web." },
    defaults: { type: "string", optional: true, description: "JSON object of group defaults: username, identityId, proxyProfileId, directProxy, jumpHostIds, startupCommand, environmentVariables, moshEnabled, moshServerPath, etEnabled, etPort." },
  },
  "vault.group.update": {
    path: { type: "string", description: "Existing group path." },
    newPath: { type: "string", optional: true, description: "Optional replacement path to rename or move the group and descendants." },
    defaults: { type: "string", optional: true, description: "JSON object containing only group defaults to change." },
  },
  "vault.group.delete": {
    path: { type: "string", description: "Group path to delete, including descendants." },
    deleteHosts: { type: "string", optional: true, description: "Set true to delete hosts in the group; default moves them to the root." },
  },
  "vault.snippets.list": {},
  "vault.snippets.get": {
    snippetId: { type: "string", description: "Snippet ID." },
  },
  "vault.snippets.run": {
    snippetId: { type: "string", description: "Snippet ID to run." },
    sessionId: { type: "string", description: "Terminal session ID to execute on." },
    variables: { type: "string", optional: true, description: "JSON object of snippet variable values." },
    wait: { type: "string", optional: true, description: "Set to true to wait for script completion when kind=script." },
  },
  "vault.snippets.create": {
    label: { type: "string", description: "Snippet or script label." },
    content: { type: "string", description: "Snippet command text or script JavaScript source." },
    kind: { type: "string", optional: true, description: "snippet (default) or script for nct automation." },
    tags: { type: "string", optional: true, description: "Optional JSON array of tag strings." },
    targets: { type: "string", optional: true, description: "Optional JSON array of vault host IDs." },
    targetGroups: { type: "string", optional: true, description: "Optional JSON array of dynamic vault group paths." },
    targetsAllHosts: { type: "string", optional: true, description: "Set true to target all connectable hosts." },
    package: { type: "string", optional: true, description: "Optional vault package path." },
    shortkey: { type: "string", optional: true, description: "Optional keyboard shortcut." },
    noAutoRun: { type: "string", optional: true, description: "For text snippets: paste without pressing Enter." },
    multiLineRunMode: { type: "string", optional: true, description: "For multi-line text snippets: paste (default) or lineDelay." },
    language: { type: "string", optional: true, description: "javascript or python (UI label only; runtime is JS)." },
    description: { type: "string", optional: true, description: "Optional script description." },
    trigger: { type: "string", optional: true, description: "manual, onConnect, or onOutput (scripts)." },
    triggerPattern: { type: "string", optional: true, description: "Regex when trigger=onOutput." },
  },
  "vault.snippets.update": {
    snippetId: { type: "string", description: "Snippet ID to update." },
    label: { type: "string", optional: true, description: "New label." },
    content: { type: "string", optional: true, description: "New command or script source." },
    kind: { type: "string", optional: true, description: "snippet or script." },
    tags: { type: "string", optional: true, description: "Optional JSON array of tag strings." },
    targets: { type: "string", optional: true, description: "Optional JSON array of vault host IDs." },
    targetGroups: { type: "string", optional: true, description: "Optional JSON array of dynamic vault group paths." },
    targetsAllHosts: { type: "string", optional: true, description: "Set true to target all connectable hosts." },
    package: { type: "string", optional: true, description: "Optional vault package path." },
    shortkey: { type: "string", optional: true, description: "Optional keyboard shortcut." },
    noAutoRun: { type: "string", optional: true, description: "For text snippets: paste without pressing Enter." },
    multiLineRunMode: { type: "string", optional: true, description: "For multi-line text snippets: paste (default) or lineDelay." },
    language: { type: "string", optional: true, description: "javascript or python." },
    description: { type: "string", optional: true, description: "Optional script description." },
    trigger: { type: "string", optional: true, description: "manual, onConnect, or onOutput." },
    triggerPattern: { type: "string", optional: true, description: "Regex when trigger=onOutput." },
  },
  "vault.snippets.delete": {
    snippetId: { type: "string", description: "Snippet ID to delete." },
  },
  "vault.scripts.list": {},
  "vault.scripts.get": {
    scriptId: { type: "string", description: "Automation script ID." },
  },
  "vault.scripts.create": {
    label: { type: "string", description: "Script label." },
    content: { type: "string", description: "JavaScript automation source using nct.* API." },
    tags: { type: "string", optional: true, description: "Optional JSON array of tag strings." },
    targets: { type: "string", optional: true, description: "Optional JSON array of vault host IDs." },
    targetGroups: { type: "string", optional: true, description: "Optional JSON array of dynamic vault group paths." },
    targetsAllHosts: { type: "string", optional: true, description: "Set true to target all connectable hosts." },
    package: { type: "string", optional: true, description: "Optional vault package path." },
    description: { type: "string", optional: true, description: "Optional script description." },
    trigger: { type: "string", optional: true, description: "manual (default), onConnect, or onOutput." },
    triggerPattern: { type: "string", optional: true, description: "Regex when trigger=onOutput." },
  },
  "vault.scripts.update": {
    scriptId: { type: "string", description: "Script ID to update." },
    label: { type: "string", optional: true, description: "New label." },
    content: { type: "string", optional: true, description: "New JavaScript source." },
    tags: { type: "string", optional: true, description: "Optional JSON array of tag strings." },
    targets: { type: "string", optional: true, description: "Optional JSON array of vault host IDs." },
    targetGroups: { type: "string", optional: true, description: "Optional JSON array of dynamic vault group paths." },
    targetsAllHosts: { type: "string", optional: true, description: "Set true to target all connectable hosts." },
    package: { type: "string", optional: true, description: "Optional vault package path." },
    description: { type: "string", optional: true, description: "Optional script description." },
    trigger: { type: "string", optional: true, description: "manual, onConnect, or onOutput." },
    triggerPattern: { type: "string", optional: true, description: "Regex when trigger=onOutput." },
  },
  "vault.scripts.delete": {
    scriptId: { type: "string", description: "Script ID to delete." },
  },
  "vault.scripts.run": {
    scriptId: { type: "string", description: "Script ID to run." },
    sessionId: { type: "string", description: "Terminal session ID." },
    wait: { type: "string", optional: true, description: "Set to true to block until the script completes." },
  },
  "vault.scripts.reference": {},
  "vault.scripts.runs.list": {
    sessionId: { type: "string", optional: true, description: "Optional terminal session ID filter." },
  },
  "vault.scripts.run.stop": {
    runId: { type: "string", description: "Script run ID from scripts_run or scripts_runs_list." },
  },
  "vault.scripts.run.pause": {
    runId: { type: "string", description: "Script run ID to pause." },
  },
  "vault.scripts.run.resume": {
    runId: { type: "string", description: "Script run ID to resume." },
  },
  "vault.scripts.targets.set": {
    scriptId: { type: "string", description: "Script ID." },
    targets: { type: "string", optional: true, description: "JSON array of vault host IDs (omit when targetsAllHosts=true)." },
    targetGroups: { type: "string", optional: true, description: "JSON array of dynamic vault group paths (omit when targetsAllHosts=true)." },
    targetsAllHosts: { type: "string", optional: true, description: "Set true to target all connectable hosts." },
  },
  "vault.host.connectScripts.list": {
    hostId: { type: "string", description: "Vault host ID." },
  },
  "vault.host.connectScripts.set": {
    hostId: { type: "string", description: "Vault host ID." },
    scriptIds: { type: "string", description: "JSON array of onConnect script IDs in run order." },
  },
  "portforward.rules.list": {},
  "portforward.rules.create": {
    label: { type: "string", optional: true, description: "Rule label." },
    type: { type: "string", description: "local, remote, or dynamic." },
    localPort: { type: "number", description: "Local listening port (1-65535)." },
    bindAddress: { type: "string", optional: true, description: "Bind address; default 127.0.0.1." },
    remoteHost: { type: "string", optional: true, description: "Required except for dynamic forwarding." },
    remotePort: { type: "number", optional: true, description: "Required except for dynamic forwarding." },
    hostId: { type: "string", description: "Vault host ID used for the tunnel." },
    autoStart: { type: "string", optional: true, description: "true or false." },
    autoReconnect: { type: "string", optional: true, description: "true or false. Reconnect automatically after unexpected disconnects." },
  },
  "portforward.rules.update": {
    ruleId: { type: "string", description: "Port forwarding rule ID." },
    label: { type: "string", optional: true, description: "New rule label." },
    type: { type: "string", optional: true, description: "local, remote, or dynamic." },
    localPort: { type: "number", optional: true, description: "Local listening port." },
    bindAddress: { type: "string", optional: true, description: "Bind address." },
    remoteHost: { type: "string", optional: true, description: "Remote host." },
    remotePort: { type: "number", optional: true, description: "Remote port." },
    hostId: { type: "string", optional: true, description: "Vault host ID used for the tunnel." },
    autoStart: { type: "string", optional: true, description: "true or false." },
    autoReconnect: { type: "string", optional: true, description: "true or false. Reconnect automatically after unexpected disconnects." },
  },
  "portforward.rules.duplicate": {
    ruleId: { type: "string", description: "Port forwarding rule ID to copy." },
  },
  "portforward.rules.delete": {
    ruleId: { type: "string", description: "Port forwarding rule ID to delete." },
  },
  "portforward.tunnels.list": {},
  "portforward.start": {
    ruleId: { type: "string", description: "Port forwarding rule ID." },
  },
  "portforward.stop": {
    ruleId: { type: "string", description: "Port forwarding rule ID." },
  },
  "harness.tool_output.read": {
    handleId: { type: "string", description: "Tool output handle id from a prior truncated result." },
    mode: { type: "string", optional: true, description: "Which portion to read: head, tail, range, search, or bounded full." },
    maxChars: { type: "number", optional: true, description: "Requested characters to return. The service enforces a hard upper bound." },
    offset: { type: "number", optional: true, description: "Zero-based character offset for range reads or search continuation." },
    query: { type: "string", optional: true, description: "Case-insensitive search text when mode is search." },
  },
  "harness.workspace.get_info": {},
  "harness.workspace.get_session_info": {
    sessionId: { type: "string", description: "The session ID to get information about." },
  },
  "harness.terminal.read_context": {
    sessionId: { type: "string", optional: true, description: "Terminal session ID. Required when the current AI scope contains more than one terminal." },
    range: { type: "string", optional: true, description: "Which terminal slice to read: viewport, tail, head, or lines. Defaults to viewport." },
    startLine: { type: "number", optional: true, description: "Zero-based terminal buffer line to start from when range is lines." },
    maxLines: { type: "number", optional: true, description: "Maximum terminal rows to return. Defaults to 80, capped at 300." },
  },
  "harness.remote_desktop.read_screen": {
    sessionId: { type: "string", optional: true, description: "Remote desktop (VNC/RDP) session ID. Optional when the current AI scope contains only one remote desktop session." },
    quality: { type: "string", optional: true, description: "Capture quality preset: standard (default, up to 1280px max edge) or high (up to 1920px max edge for dense text)." },
    cropX: { type: "number", optional: true, description: "Optional crop left edge in 0-1000 normalized permille coordinates of the full desktop width." },
    cropY: { type: "number", optional: true, description: "Optional crop top edge in 0-1000 normalized permille coordinates of the full desktop height." },
    cropWidth: { type: "number", optional: true, description: "Optional crop width in 1-1000 normalized permille coordinates. Must be provided together with cropX, cropY, and cropHeight." },
    cropHeight: { type: "number", optional: true, description: "Optional crop height in 1-1000 normalized permille coordinates. Must be provided together with cropX, cropY, and cropWidth." },
    grid: { type: "string", optional: true, description: "Set to true to draw a translucent 0-1000 global coordinate grid overlay on the captured screenshot (useful before clicking with remote_desktop_act). Default false." },
  },
  "harness.remote_desktop.act": {
    sessionId: { type: "string", optional: true, description: "Remote desktop (VNC/RDP) session ID. Optional when the current AI scope contains only one remote desktop session." },
    actions: {
      type: "string",
      description: "JSON array of 1-12 mouse/keyboard actions in 0-1000 normalized permille coordinates. Supported types: click ({type:\"click\",x,y,button?,clickCount?,modifiers?}), move ({type:\"move\",x,y}), drag ({type:\"drag\",fromX,fromY,toX,toY,button?,steps?}), scroll ({type:\"scroll\",x,y,deltaX?,deltaY?}), type ({type:\"type\",text}), key ({type:\"key\",key}), wait ({type:\"wait\",ms}).",
    },
    captureAfter: { type: "string", optional: true, description: "Set to false to skip capturing a post-action verification screenshot. Default true." },
    settleMs: { type: "number", optional: true, description: "Milliseconds to wait after actions before capturing the post-action screenshot (default 350, clamped 0-3000)." },
    quality: { type: "string", optional: true, description: "Post-action screenshot quality preset: standard (default) or high." },
    grid: { type: "string", optional: true, description: "Set to true to overlay a 0-1000 coordinate grid on the post-action screenshot. Default false." },
  },
  "harness.web.search": {
    query: { type: "string", description: "The search query to look up on the web." },
    maxResults: { type: "number", optional: true, description: "Maximum number of search results to return." },
  },
  "harness.url.fetch": {
    url: { type: "string", description: "The HTTPS URL to fetch." },
    maxLength: { type: "number", optional: true, description: "Maximum characters to return (default 50000)." },
  },
});

/** Long-form model guidance appended to terminal tool descriptions from catalog. */
const MODEL_DESCRIPTION_HINTS = Object.freeze({
  "session.environment":
    "Call this first for any task involving a live Netcatty terminal, remote server, SSH session, SFTP path, or terminal tab. Select the target by label or hostname, then pass its sessionId to terminal and SFTP tools. Call it again after the user opens, closes, or renames a session.",
  "terminal.execute":
    "Use this instead of the local shell when the command is intended for a Netcatty terminal or remote host. Call get_environment first to resolve the sessionId. Use only for commands expected to finish within about 60 seconds. For long-running commands use terminal_start and terminal_poll. Commands run in an isolated subshell of the visible terminal: the user sees the output live, but shell state such as cd, export, or set does not persist between calls — use absolute paths or combine cd with the command (cd /path && cmd). If the shell prompt cannot be recognized while the connection is alive and no busy signal is present, the command is NOT sent and the tool returns SHELL_READINESS_UNKNOWN (a recoverable, non-terminal result, not a failed command): do not blind-type into a possible password prompt — inspect the terminal read-only with get_environment or terminal_read_context, re-check readiness after the user presses Enter, reuse another idle session, or ask the user to confirm the prompt before retrying.",
  "terminal.executeBulk":
    "Call get_environment first to resolve sessionIds, and pass them as a JSON array of 2-20 unique ids. All ids are checked before anything is sent: if any id is out of scope, disconnected, busy or blocked by the safety policy, the call fails and no command runs on any host. Use only for commands expected to finish within about 60 seconds; every host gets the same timeout. Hosts with identical results are grouped; each group reports status, exitCode and stdout. A non-zero exitCode is a normal result, not a tool failure. Each confirm-mode call needs a fresh user approval listing every host. For a single session use terminal_execute; this tool rejects fewer than 2.",
  "terminal.start":
    "Use this instead of the local shell for long-running commands on a Netcatty terminal or remote host. Call get_environment first to resolve the sessionId. Prefer for builds, scans, log-following, or anything likely to exceed about 2 minutes. Shell state such as cd or export does not persist between calls — combine cd with the command.",
  "terminal.poll":
    "Wait at least about 30 seconds between polls unless output justifies checking sooner.",
  "terminal.sendKeys":
    "For programs waiting for input: Y/n prompts, menus/TUIs, pagers, Ctrl+C. Read the screen first. No readiness or blocklist check. Fails while terminal_execute runs on the session.",
  "terminal.startBulk":
    "Call get_environment first and pass 2-20 unique sessionIds as a JSON array. All ids are checked before anything starts: if any id is out of scope, disconnected, busy or blocked by the safety policy, no job starts on any host. Each confirm-mode call needs a fresh user approval listing every host. Returns a bulkId and one jobId per host; poll and stop them with terminal_poll_bulk and terminal_stop_bulk. Jobs keep running if the agent run is stopped. For one session use terminal_start; for short commands use terminal_execute_bulk.",
  "terminal.pollBulk":
    "Pass each job's nextOffset in offsets to get only new output. Each job returns at most about 4 KB, less when many jobs are busy; when there is more, the newest output is returned and skippedChars says how much was skipped. Use terminal_poll on one job for its full output. allCompleted is true when no job is running. Wait at least about 30 seconds between polls unless output justifies checking sooner.",
  "vault.host.notes.get":
    "Host metadata notes on a saved host — not Vault → Notes sidebar entries.",
  "vault.host.notes.set":
    "Host metadata notes on a saved host — not Vault → Notes sidebar entries. Prefer vault_notes_create/update when the user wants vault notes they can open in the Notes sidebar.",
  "vault.host.open":
    "External MCP never reuses user tabs. Reuse-first: if this hostId already has an eligible connected or connecting session with matching connection settings (including one auto-reconnecting after a drop, which keeps the same sessionId), that sessionId is returned and no new tab is opened — retry terminal_execute against it rather than reopening the host. Open a new tab only when get_environment shows no session for the host, when the task truly needs a parallel connection, or with newTab true. Call session_close when finished only for a newly opened session (reused is not true). A reused session keeps its original owner; do not close it as task cleanup. Disconnected or restored tabs needing user action are not reused. Connection may still be establishing when the tool returns — use get_environment or wait briefly before terminal_execute if needed. Auth prompts (passphrase / keyboard-interactive) still require the user in the Netcatty UI.",
  "vault.host.list":
    "Use when the user names a saved Netcatty host but get_environment has no matching live session. Resolve the hostId here, call host_open, then call get_environment to obtain the new sessionId. Use query with the host name the user gave, or group, to narrow the list instead of returning every host.",
  "vault.host.import":
    "Only for text in known export formats (PuTTY reg, MobaXterm ini, CSV template, SecureCRT, FinalShell JSON, ssh_config). If attached host text is unknown or auto-detection fails, use read_attachment content, extract fields yourself, and call vault_hosts_create.",
  "vault.hosts.create":
    "Use when the user wants to add/create a host in Vault → Hosts (创建主机、SSH 连接凭据). NOT for Vault → Notes sidebar docs. Put SSH password in password, or a local private-key file path in keyPath. If that key is encrypted and the user supplied its passphrase, put it in passphrase so later connections do not prompt. Put long remarks/admin tables in host notes. Never fall back to vault_notes_create if this fails.",
  "vault.host.update":
    "Update only fields the user requested. Use vault_hosts_list first to resolve hostId. Empty group, tags, notes, password, keyPath, or passphrase values clear those fields or saved credentials.",
  "vault.host.delete":
    "Permanently deletes one saved host. Use vault_hosts_list first to resolve hostId and rely on the normal write approval flow before deleting.",
  "vault.note.create":
    "Use ONLY when the user wants markdown documentation in Vault → Notes sidebar (保险箱笔记). Do NOT use when the user asked to create/add a host — use vault_hosts_create instead.",
  "vault.note.update":
    "Update an existing Vault → Notes entry (visible in the vault notes sidebar).",
  "vault.note.import":
    "Import generated or attached markdown into Vault → Notes. Use content plus fileName for one document, or documents for a batch. This creates notes; it does not add SSH hosts. Confirm mode asks the user to approve the import.",
  "vault.snippets.run":
    "Text snippets (kind=snippet) paste shell commands with optional named placeholders written with two curly braces on each side. Scripts (kind=script) run via nct JavaScript runtime — use scripts_run for script-only workflows.",
  "vault.snippets.create":
    "Create vault snippets (shell text) or scripts (kind=script, nct JavaScript). For multi-step terminal automation use kind=script and call scripts_reference.",
  "vault.scripts.run":
    "Runs automation scripts in the nct JavaScript sandbox. Use wait=true to block until completion. Prefer over terminal_execute for await nct.screen.* workflows.",
  "vault.scripts.create":
    "Create nct automation scripts. Call scripts_reference first to learn the nct API, triggers, and source wrapping rules.",
  "vault.scripts.reference":
    "Returns full Netcatty automation script syntax reference (nct API, triggers, host targeting). Read before authoring scripts.",
  "vault.host.connectScripts.set":
    "Sets per-host onConnect script queue order. Global and matching dynamic-group scripts run first automatically.",
  "harness.remote_desktop.read_screen":
    "Use this for graphical VNC or RDP sessions (which have no text PTY). Start with a full-screen standard capture; pass grid=\"true\" when you need precise 0-1000 coordinates before clicking with remote_desktop_act. If small dialog or log text is hard to read, re-call with cropX/cropY/cropWidth/cropHeight (0-1000 permille coordinates) and quality=\"high\" for a crisp 1:1 native-pixel zoom.",
  "harness.remote_desktop.act":
    "Use this to interact with graphical VNC or RDP sessions (which have no text PTY). Always inspect the screen first with remote_desktop_read_screen (pass grid=\"true\" for exact 0-1000 coordinates). Batch up to 12 logical steps per call (for example click an input field, type text, and press Enter). By default a post-action verification screenshot is captured automatically after settleMs; inspect it before acting again. High-risk OS chords (Ctrl+Alt+Del, Alt+F4, Win+R, Win+L, Ctrl+Shift+Esc, Cmd+Q) always require explicit user confirmation. If USER_PREEMPTED, AI_READ_BLOCKED, or SESSION_VIEW_ONLY is returned, stop and check with the user.",
});

module.exports = {
  TOOL_INPUT_FIELDS,
  MODEL_DESCRIPTION_HINTS,
};
