// Generated from linux-command reference docs; Linux-only.
export default {
  name: "arptables",
  description: "Manage the ARP packet filtering rule table",
  options: [
    { name: "-A", description: "Append a rule to the rule chain" },
    { name: "-D", description: "Delete a rule from the specified chain" },
    { name: "-I", description: "Insert a new rule into the rule chain" },
    { name: "-R", description: "Replace the specified rule" },
    { name: "-P", description: "Set the default policy of the rule chain" },
    { name: "-F", description: "Flush the specified chain, deleting all its rules without changing the default policy" },
    { name: "-Z", description: "Zero the rule chain counters" },
    { name: "-L", description: "List the rules in the rule chain" },
    { name: "-X", description: "Delete the specified empty user-defined chain" },
    { name: "-h", description: "Display help information" },
    { name: "-j", description: "Specify the target to apply when a matching rule is added" },
    { name: "-s", description: "Specify the source IP address of the ARP packets to match" },
    { name: "-d", description: "Specify the destination IP address of the ARP packets to match" },
  ],
};
