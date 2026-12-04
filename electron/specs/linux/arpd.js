// Generated from linux-command reference docs; Linux-only.
export default {
  name: "arpd",
  description: "Collect gratuitous ARP information",
  options: [
    { name: "-l", description: "Output the ARP database to standard output and exit" },
    { name: "-f", description: "Specify the text file to read and load the arpd database from; its format is similar to “-l” output", args: { name: "file" } },
    { name: "-b", description: "Specify the arpd database file; the default location is “/var/lib/arpd.db”", args: { name: "file" } },
    { name: "-a", description: "Specify the number of queries before a target is considered dead", args: { name: "count" } },
    { name: "-k", description: "Disable broadcast queries through the kernel" },
    { name: "-n", description: "Set the cache expiration time", args: { name: "seconds" } },
  ],
};
