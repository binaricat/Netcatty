// Generated from linux-command reference docs; Linux-only.
export default {
  name: "pidof",
  description: "Find the process IDs of processes with the specified name",
  options: [
    { name: "-s", description: "Return only one process ID" },
    { name: "-c", description: "Show only processes with the same root directory" },
    { name: "-x", description: "Show processes started by scripts" },
    { name: "-o", description: "Specify process IDs not to display" },
  ],
};
