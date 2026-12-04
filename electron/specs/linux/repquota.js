// Generated from linux-command reference docs; Linux-only.
export default {
  name: "repquota",
  description: "Output disk space limit status in report format",
  options: [
    { name: "-a", description: "List usage status of partitions with quota settings in /etc/fstab, including users and groups" },
    { name: "-g", description: "List disk space limits for all groups" },
    { name: "-u", description: "List disk space limits for all users" },
    { name: "-v", description: "Show all space limits for the user or group" },
  ],
};
