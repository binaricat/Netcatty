// Generated from linux-command reference docs; Linux-only.
export default {
  name: "pfctl",
  description: "Configuration command for the PF firewall",
  options: [
    { name: "-e", description: "Start the PF firewall" },
    { name: "-d", description: "Stop the PF firewall" },
    { name: "-f", description: "Load the pf.conf rules file", args: { name: "file" } },
    { name: "-n", description: "Parse the rules file but do not load it" },
    { name: "-N", description: "Load only the NAT rules from the file" },
    { name: "-R", description: "Load only the filter rules from the file" },
    { name: "-sn", description: "Show the current NAT rules" },
    { name: "-sr", description: "Show the current filter rules" },
    { name: "-ss", description: "Show the current state table" },
    { name: "-si", description: "Show filter statistics and counters" },
    { name: "-sa", description: "Show all information that can be displayed" },
  ],
};
