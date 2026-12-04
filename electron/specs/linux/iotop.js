// Generated from linux-command reference docs; Linux-only.
export default {
  name: "iotop",
  description: "A tool for monitoring disk I/O usage",
  options: [
    { name: "-o", description: "Show only processes performing I/O." },
    { name: "-b", description: "Batch mode: non-interactive output, mainly for recording to a file." },
    { name: "-n", description: "Display NUM times; mainly used in non-interactive mode.", args: { name: "NUM" } },
    { name: "-d", description: "Display once every SEC seconds.", args: { name: "SEC" } },
    { name: "-p", description: "Monitor the process with the given PID.", args: { name: "PID" } },
    { name: "-u", description: "Monitor the processes of the given user.", args: { name: "USER" } },
  ],
};
