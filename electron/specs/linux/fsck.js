// Generated from linux-command reference docs; Linux-only.
export default {
  name: "fsck",
  description: "Check and attempt to repair errors in the file system",
  options: [
    { name: "-a", description: "Automatically repair the file system without asking any questions" },
    { name: "-A", description: "Check all file systems listed in /etc/fstab" },
    { name: "-N", description: "Do not execute; only list the actions that would actually be performed" },
    { name: "-P", description: "When used with `-A`, check all file systems simultaneously" },
    { name: "-r", description: "Use interactive mode, asking questions during repairs so the user can confirm and decide how to proceed" },
    { name: "-R", description: "When used with `-A`, skip the file system of the `/` directory and do not check it" },
    { name: "-s", description: "Perform checks sequentially rather than simultaneously" },
    { name: "-t", description: "Specify the file system type to check", args: { name: "文件系统类型" } },
    { name: "-T", description: "Do not display title information when running fsck" },
    { name: "-V", description: "Display the command execution process" },
  ],
};
