// Generated from linux-command reference docs; Linux-only.
export default {
  name: "nethogs",
  description: "Network traffic monitoring tool for the terminal",
  options: [
    { name: "-V", description: "Print the version" },
    { name: "-h", description: "Print this help" },
    { name: "-b", description: "Bughunt mode - implies tracemode" },
    { name: "-d", description: "Delay of the refresh rate in seconds; default is 1", args: { name: "seconds" } },
    { name: "-v", description: "View mode (0 = KB/s, 1 = total KB, 2 = total B, 3 = total MB); default is 0", args: { name: "mode" } },
    { name: "-c", description: "Number of updates; default is 0 (unlimited)", args: { name: "count" } },
    { name: "-t", description: "Tracemode" },
    { name: "-p", description: "Promiscuous mode (not recommended)" },
    { name: "-s", description: "Sort the output by the sent column" },
    { name: "-a", description: "Monitor all devices, including loopback/stopped ones" },
  ],
};
