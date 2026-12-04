// Generated from linux-command reference docs; Linux-only.
export default {
  name: "nstat",
  description: "nstat is a simple utility for monitoring kernel SNMP counters and network interface statistics",
  options: [
    { name: "-h", description: "Display help information" },
    { name: "-V", description: "Display command version information" },
    { name: "-z", description: "Dump zero counters, which are not shown by default" },
    { name: "-r", description: "Reset history statistics to zero" },
    { name: "-n", description: "Display nothing and only update history" },
    { name: "-a", description: "Display absolute counter values" },
    { name: "-d", description: "Run in daemon mode and collect statistics" },
    { name: "-s", description: "Do not update history" },
    { name: "-j", description: "Output in JSON format" },
  ],
};
