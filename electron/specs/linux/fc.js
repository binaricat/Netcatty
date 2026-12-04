// Generated from linux-command reference docs; Linux-only.
export default {
  name: "fc",
  description: "Display commands in the history list or modify a specified history command and execute it",
  options: [
    { name: "-e", description: "Select the editor to use; the default order is the `FCEDIT` environment variable, the `EDITOR` environment variable, then `vi`", args: { name: "ename" } },
    { name: "-l", description: "List instead of editing" },
    { name: "-n", description: "Do not output line numbers when listing (requires -l)" },
    { name: "-r", description: "List commands in reverse order, most recent first (requires -l)" },
    { name: "-s", description: "Execute command (the last command if unspecified) again after replacing pat with rep", args: { name: "pat=rep" } },
  ],
};
