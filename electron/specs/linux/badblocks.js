// Generated from linux-command reference docs; Linux-only.
export default {
  name: "badblocks",
  description: "Find damaged blocks on a disk.",
  options: [
    { name: "-b", description: "Specify the disk block size in bytes", args: { name: "区块大小" } },
    { name: "-o", description: "Write the check results to the specified output file", args: { name: "输出文件" } },
    { name: "-s", description: "Show progress during the check" },
    { name: "-v", description: "Show detailed information during execution" },
    { name: "-w", description: "Perform a write test during the check" },
  ],
};
