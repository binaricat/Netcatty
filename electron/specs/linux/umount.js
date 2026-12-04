// Generated from linux-command reference docs; Linux-only.
export default {
  name: "umount",
  description: "Unmount an already mounted filesystem",
  options: [
    { name: "-a", description: "Unmount all filesystems recorded in /etc/mtab" },
    { name: "-h", description: "Display help" },
    { name: "-n", description: "Do not write information to /etc/mtab when unmounting" },
    { name: "-r", description: "If unmounting fails, try to remount the filesystem in read-only mode" },
    { name: "-t", description: "Only unmount the filesystem specified by this option", args: { name: "文件系统类型" } },
    { name: "-v", description: "Display detailed information during execution" },
    { name: "-V", description: "Display version information" },
  ],
};
