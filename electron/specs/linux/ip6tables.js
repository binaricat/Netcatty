// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ip6tables",
  description: "Firewall software in Linux",
  options: [
    { name: "-t", description: "Specify the table to operate on.", args: { name: "表" } },
    { name: "-A", description: "Append an entry to the rule chain." },
    { name: "-D", description: "Delete an entry from the rule chain." },
    { name: "-I", description: "Insert an entry into the rule chain." },
    { name: "-R", description: "Replace an entry in the rule chain." },
    { name: "-L", description: "List the existing entries in the rule chain." },
    { name: "-F", description: "Flush the existing entries in the rule chain." },
    { name: "-Z", description: "Zero the packet and byte counters in the rule chain." },
    { name: "-N", description: "Create a new user-defined rule chain." },
    { name: "-P", description: "Define the default target in the rule chain." },
    { name: "-h", description: "Display help information." },
    { name: "-p", description: "Specify the packet protocol type to match." },
    { name: "-s", description: "Specify the source IP address of packets to match." },
    { name: "-j", description: "Specify the target to jump to.", args: { name: "目标" } },
    { name: "-i", description: "Specify the network interface where packets enter this host.", args: { name: "网络接口" } },
    { name: "-o", description: "Specify the network interface used by packets leaving this host.", args: { name: "网络接口" } },
    { name: "-c", description: "Initialize the packet and byte counters when performing insert, append, or replace operations.", args: { name: "计数器" } },
  ],
};
