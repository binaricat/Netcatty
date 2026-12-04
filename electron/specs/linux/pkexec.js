// Generated from linux-command reference docs; Linux-only.
export default {
  name: "pkexec",
  description: "Execute a command as another user",
  options: [
    { name: "--version", description: "Output the version number and exit" },
    { name: "--disable-internal-agent", description: "Avoid registering its own textual authentication agent" },
    { name: "--help", description: "Output help text and exit" },
    { name: "--keep-cwd", description: "Keep the current working directory; the default location is /home/<username>/" },
    { name: "--user", description: "Username to run as", args: { name: "username" } },
  ],
};
