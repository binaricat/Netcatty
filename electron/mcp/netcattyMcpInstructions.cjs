"use strict";

const NETCATTY_MCP_SERVER_INSTRUCTIONS =
  "Call get_environment first; external MCP sees only AI tabs. Select by label or hostname and pass sessionId. Never use the local shell for Netcatty commands. No match? Use vault_hosts_list and host_open. 15 core tools start loaded. Use load_netcatty_tools: sessions, terminal_bulk, attachments, sftp_advanced, vault_hosts, vault_notes, snippets, scripts, portforward, or all. For disconnected in-scope sessions, load sessions; use session_reconnect/session_recover instead of host_open (creates a new tab).";

module.exports = { NETCATTY_MCP_SERVER_INSTRUCTIONS };
