// Generated from linux-command reference docs; Linux-only.
export default {
  name: "pvscan",
  description: "Scan all hard disks in the system and list the physical volumes",
  options: [
    { name: "-d", description: "Debug mode" },
    { name: "-e", description: "Only show physical volumes that belong to exported volume groups" },
    { name: "-n", description: "Only show physical volumes that do not belong to any volume group" },
    { name: "-s", description: "Use short-format output" },
    { name: "-u", description: "Show UUIDs" },
  ],
};
