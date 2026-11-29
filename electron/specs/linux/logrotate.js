// Generated from linux-command reference docs; Linux-only.
export default {
  name: "logrotate",
  description: "Rotate, compress, and delete system log files",
  options: [
    { name: "--help", description: "Show online help" },
    { name: ["-d","--debug"], description: "Show the command execution process in detail for troubleshooting or understanding program behavior" },
    { name: ["-f","--force"], description: "Force the log maintenance operation even if logrotate thinks it is not needed" },
    { name: ["-s","--state"], description: "Use the specified state file", args: { name: "状态文件" } },
    { name: ["-v","--version"], description: "Show the command execution process" },
    { name: "-usage", description: "Display the basic usage of the command" },
  ],
};
