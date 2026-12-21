# SSH shell integration

If Catty or an MCP client cannot recognize a custom or multiline prompt,
edit the SSH host, open **Terminal Behavior**, turn on **Shell integration**,
save and reconnect. The setting is off by default. It applies to new sessions
for that host, including copied tabs. Turn it off and reconnect to restore
the normal SSH shell request.

Netcatty requests a PTY and uses SSH `exec` to start the interactive login
shell with session-scoped OSC 133 markers. The markers tell Netcatty when the
prompt starts, where input begins and when a command runs or finishes.
Netcatty still checks for pending input before sending a command.

- **Zsh** uses a private temporary directory for startup. The bootstrap
  removes its temporary file and directory, restores `ZDOTDIR` and loads
  the user's startup files. Powerlevel10k handles its own markers.
- **Bash** uses `PROMPT_COMMAND` when available. Profiles that replace the
  hook can prevent integration. Bash versions before 4.4 lack the `PS0`
  command-start marker.
- **Fish** uses native prompt markers when supported and enabled, with
  session hooks as a fallback.

The integration does not edit remote shell profiles. It is skipped for network
devices, recognized single-channel hosts, JumpServer/KoKo and Windows OpenSSH.
If the server explicitly rejects the exec request, Netcatty retries with a
normal SSH shell. A server that accepts the request and then terminates the
process may require turning the setting off.
