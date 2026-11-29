// Generated from linux-command reference docs; Linux-only.
export default {
  name: "mii-tool",
  description: "Tool for configuring the negotiation mode of network devices",
  options: [
    { name: "-V", description: "Display version information" },
    { name: "-v", description: "Display information about network interfaces" },
    { name: "-R", description: "Reset MII to the on state" },
    { name: "-r", description: "Restart autonegotiation mode" },
    { name: "-w", description: "Watch for changes in the network interface link state" },
    { name: "-l", description: "Log events to the system log" },
    { name: "-A", description: "Specify the media type for the network interface", args: { name: "media" } },
    { name: "-F", description: "Change the negotiation mode of the network interface", args: { name: "media" } },
  ],
};
