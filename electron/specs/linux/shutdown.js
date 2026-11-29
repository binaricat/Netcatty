// Generated from linux-command reference docs; Linux-only.
export default {
  name: "shutdown",
  description: "Command used to shut down the system",
  options: [
    { name: "-c", description: "Cancel a pending shutdown (e.g. one started with shutdown -h 11:50)" },
    { name: "-f", description: "Skip fsck on reboot" },
    { name: "-F", description: "Run fsck on reboot" },
    { name: "-h", description: "Power off the system" },
    { name: "-k", description: "Only send a warning message to all users; do not actually shut down" },
    { name: "-n", description: "Do not call init to shut down; let shutdown do it itself" },
    { name: "-r", description: "Reboot after shutting down" },
    { name: "-t", description: "Number of seconds to delay between sending the warning message and deleting the message", args: { name: "秒数" } },
  ],
};
