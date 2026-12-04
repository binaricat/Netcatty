// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ip6tables-save",
  description: "Save the ip6tables table configuration",
  options: [
    { name: "-c", description: "Save the current packet and byte counter values when saving the iptables tables." },
    { name: "-t", description: "Specify the name of the table to save.", args: { name: "表名" } },
  ],
};
