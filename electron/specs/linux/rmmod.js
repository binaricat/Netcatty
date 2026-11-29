// Generated from linux-command reference docs; Linux-only.
export default {
  name: "rmmod",
  description: "Remove the specified kernel module from the running kernel",
  options: [
    { name: "-v", description: "Show detailed information about command execution" },
    { name: "-f", description: "Force removal of the module; this option is dangerous" },
    { name: "-w", description: "Wait until the module can be removed before removing it" },
    { name: "-s", description: "Send error messages to syslog" },
  ],
};
