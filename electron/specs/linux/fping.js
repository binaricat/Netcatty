// Generated from linux-command reference docs; Linux-only.
export default {
  name: "fping",
  description: "Check whether hosts are alive",
  options: [
    { name: "-a", description: "Show hosts that are alive" },
    { name: "-b", description: "Size of the ping packet (default 56)", args: { name: "size" } },
    { name: "-c", description: "Number of pings per target (default 1)", args: { name: "count" } },
    { name: "-f", description: "Read the target list from a file (cannot be used with -g)", args: { name: "file" } },
    { name: "-l", description: "Send pings in a loop" },
    { name: "-g", description: "Generate the target list from specified start and end addresses, which may cover a network segment", args: { name: "address" } },
    { name: "-u", description: "Show unreachable targets" },
  ],
};
