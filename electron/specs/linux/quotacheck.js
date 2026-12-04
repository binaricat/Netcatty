// Generated from linux-command reference docs; Linux-only.
export default {
  name: "quotacheck",
  description: "Check disk space usage and limits",
  options: [
    { name: "-a", description: "Scan partitions that have quota settings in /etc/fstab" },
    { name: "-c", description: "Perform a new scan of the target filesystem and create new quota files" },
    { name: "-d", description: "Show the execution process in detail for troubleshooting or understanding program behavior" },
    { name: "-g", description: "When scanning disk space, count the directories and files used by each group ID" },
    { name: "-R", description: "Exclude the partition containing the root directory" },
    { name: "-u", description: "When scanning disk space, count the directories and files used by each user ID" },
    { name: "-v", description: "Show the command execution process" },
  ],
};
