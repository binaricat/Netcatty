// Generated from linux-command reference docs; Linux-only.
export default {
  name: "reboot",
  description: "Restart the running Linux operating system",
  options: [
    { name: "-d", description: "Do not write data to the /var/tmp/wtmp record file when rebooting; this option implies -n" },
    { name: "-f", description: "Force a reboot without invoking the shutdown command" },
    { name: "-i", description: "Shut down all network interfaces before rebooting" },
    { name: "-n", description: "Do not check for unfinished processes before rebooting" },
    { name: "-w", description: "Test only; do not really reboot the system, just write reboot data to the wtmp record file in /var/log" },
  ],
};
