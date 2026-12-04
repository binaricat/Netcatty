// Generated from linux-command reference docs; Linux-only.
export default {
  name: "vmstat",
  description: "Display virtual memory statistics",
  options: [
    { name: "-a", description: "Display active pages" },
    { name: "-f", description: "Display the total number of processes created since boot" },
    { name: "-m", description: "Display slab information" },
    { name: "-n", description: "Display header information only once" },
    { name: "-s", description: "Display event counters and memory statistics in table form" },
    { name: "-d", description: "Report disk statistics" },
    { name: "-p", description: "Display the status of the specified disk partition" },
    { name: "-S", description: "Unit for the displayed values" },
  ],
};
