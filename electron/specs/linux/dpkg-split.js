// Generated from linux-command reference docs; Linux-only.
export default {
  name: "dpkg-split",
  description: "Split large packages into small ones on Debian Linux",
  options: [
    { name: "-S", description: "Set the maximum size of each split file (in bytes)", args: { name: "size" } },
    { name: "-s", description: "Split a package" },
    { name: "-j", description: "Join the split parts together", args: { name: "分块文件" } },
    { name: "-I", description: "Show information about a split file", args: { name: "分块文件" } },
    { name: "-l", description: "List the mismatched parts" },
    { name: "--discard", description: "Ignore the mismatched parts", args: { name: "文件名" } },
  ],
};
