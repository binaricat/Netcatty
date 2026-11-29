// Generated from linux-command reference docs; Linux-only.
export default {
  name: "firewall-cmd",
  description: "A firewall tool used on Linux, similar to iptables",
  options: [
    { name: ["-h","--help"], description: "Display help information" },
    { name: ["-V","--version"], description: "Display version information (this option cannot be combined with other options)" },
    { name: ["-q","--quiet"], description: "Do not print status messages" },
    { name: "--state", description: "Display the status of firewalld" },
    { name: "--reload", description: "Reload without interrupting services" },
    { name: "--complete-reload", description: "Reload and interrupt all connections" },
    { name: "--runtime-to-permanent", description: "Save the current firewall rules permanently" },
    { name: "--check-config", description: "Check configuration correctness" },
    { name: "--get-log-denied", description: "Get the denied-log setting" },
    { name: "--set-log-denied", description: "Set the denied-log setting; must be one of 'all', 'unicast', 'broadcast', 'multicast', 'off'", args: { name: "value" } },
  ],
};
