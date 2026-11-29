// Generated from linux-command reference docs; Linux-only.
export default {
  name: "lscpu",
  description: "Display information about the CPU architecture",
  options: [
    { name: ["-a","--all"], description: "Print online and offline CPUs (the default for -e)" },
    { name: ["-b","--online"], description: "Print online CPUs only (the default for -p)" },
    { name: ["-c","--offline"], description: "Print offline CPUs" },
    { name: ["-e","--extended"], description: "Print in an extended readable format", args: { name: "list" } },
    { name: ["-p","--parse"], description: "Print in a parsable format", args: { name: "list" } },
    { name: ["-s","--sysroot"], description: "Use the specified directory as the system root directory", args: { name: "dir" } },
    { name: ["-x","--hex"], description: "Print hexadecimal masks instead of CPU lists" },
    { name: ["-h","--help"], description: "Display this help and exit" },
    { name: ["-V","--version"], description: "Output version information and exit" },
  ],
};
