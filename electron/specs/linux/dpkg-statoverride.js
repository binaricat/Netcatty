// Generated from linux-command reference docs; Linux-only.
export default {
  name: "dpkg-statoverride",
  description: "Override file ownership and mode on Debian Linux",
  options: [
    { name: "--add", description: "Add an override for a file", args: { name: "file" } },
    { name: "--remove", description: "Remove an override for a file", args: { name: "file" } },
    { name: "--list", description: "List all overrides" },
    { name: "--update", description: "Immediately apply the override if the file exists" },
  ],
};
