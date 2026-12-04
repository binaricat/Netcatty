// Generated from linux-command reference docs; Linux-only.
export default {
  name: "route",
  description: "Display and configure the static routing table in Linux",
  options: [
    { name: "-A", description: "Set the address type" },
    { name: "-C", description: "Print the Linux kernel routing cache" },
    { name: "-v", description: "Verbose mode" },
    { name: "-n", description: "Do not perform reverse DNS lookup; display numeric IP addresses directly" },
    { name: "-e", description: "Display the routing table in netstat format" },
    { name: "-net", description: "Routing table entry for a network" },
    { name: "-host", description: "Routing table entry for a host" },
  ],
};
