// Generated from linux-command reference docs; Linux-only.
export default {
  name: "enable",
  description: "Enable or disable shell builtin commands",
  options: [
    { name: "-a", description: "Print all builtin commands, whether enabled or disabled" },
    { name: "-d", description: "Remove a builtin command loaded from a dynamic library" },
    { name: "-n", description: "Disable a builtin command or display disabled builtin commands" },
    { name: "-p", description: "Print in a reusable format" },
    { name: "-s", description: "Show only enabled POSIX standard builtin commands" },
    { name: "-f", description: "Load a builtin command from a dynamic library", args: { name: "filename" } },
    { name: "-ns", description: "Print disabled POSIX standard builtin commands" },
    { name: "-as", description: "Print POSIX standard builtin commands, whether enabled or disabled" },
  ],
};
