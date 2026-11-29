// Generated from linux-command reference docs; Linux-only.
export default {
  name: "halt",
  description: "Shut down a running Linux operating system",
  options: [
    { name: "-d", description: "Do not record the shutdown in wtmp" },
    { name: "-f", description: "Force a shutdown without calling shutdown regardless of the current runlevel" },
    { name: "-i", description: "Shut down all network interfaces before halting" },
    { name: "-n", description: "Do not run sync before halting" },
    { name: "-p", description: "Run poweroff after halting" },
    { name: "-w", description: "Only record the shutdown in wtmp without actually stopping the system" },
  ],
};
