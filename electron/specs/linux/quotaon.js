// Generated from linux-command reference docs; Linux-only.
export default {
  name: "quotaon",
  description: "Activate the disk quota feature for a specified filesystem in the Linux kernel",
  options: [
    { name: "-a", description: "Enable space limits for partitions that have quota settings in /ect/fstab" },
    { name: "-g", description: "Enable disk space limits for groups" },
    { name: "-u", description: "Enable disk space limits for users" },
    { name: "-v", description: "Show the command execution process" },
  ],
};
