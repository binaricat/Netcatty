// Generated from linux-command reference docs; Linux-only.
export default {
  name: "iptables-save",
  description: "Back up the configuration of iptables tables",
  options: [
    { name: "-c", description: "Also save the current packet and byte counter values when saving tables." },
    { name: "-t", description: "Specify the name of the table to save.", args: { name: "table" } },
  ],
};
