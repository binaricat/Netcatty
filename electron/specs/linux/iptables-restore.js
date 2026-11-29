// Generated from linux-command reference docs; Linux-only.
export default {
  name: "iptables-restore",
  description: "Restore the configuration of iptables tables",
  options: [
    { name: "-c", description: "Also restore the current packet and byte counter values when restoring tables." },
    { name: "-t", description: "Specify the name of the table to restore.", args: { name: "table" } },
  ],
};
