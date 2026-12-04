// Generated from linux-command reference docs; Linux-only.
export default {
  name: "poweroff",
  description: "Shut down the Linux system; the shutdown record is written to the /var/log/wtmp log file",
  options: [
    { name: "-n", description: "Do not sync before shutting down" },
    { name: "-p", description: "Power off when invoked as halt" },
    { name: "-v", description: "Increase output, including messages" },
    { name: "-q", description: "Reduce output to only error messages" },
    { name: "-w", description: "Do not actually shut down the system; only write to the /var/log/wtmp file" },
    { name: "-f", description: "Force shutdown without calling shutdown" },
  ],
};
