// Generated from linux-command reference docs; Linux-only.
export default {
  name: "quotaoff",
  description: "Disable the disk quota feature for a specified filesystem in the Linux kernel",
  options: [
    { name: "-a", description: "Turn off space limits for partitions that have quota settings in /etc/fstab" },
    { name: "-g", description: "Turn off disk space limits for groups" },
    { name: "-u", description: "Turn off disk space limits for users" },
    { name: "-v", description: "Show the command execution process" },
  ],
};
