// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ip6tables-restore",
  description: "Restore the ip6tables tables",
  options: [
    { name: "-c", description: "Restore the current packet and byte counter values when restoring the iptables tables." },
    { name: "-t", description: "Specify the name of the table to restore.", args: { name: "表名" } },
  ],
};
