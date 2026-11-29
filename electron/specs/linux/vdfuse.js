// Generated from linux-command reference docs; Linux-only.
export default {
  name: "vdfuse",
  description: "Tool for mounting VirtualBox VDI partition files",
  options: [
    { name: "-h", description: "Show help" },
    { name: "-r", description: "Read-only" },
    { name: "-t", description: "Type (VDI, VMDK, VHD, or raw; default: auto)", args: { name: "类型" } },
    { name: "-f", description: "Image file", args: { name: "镜像文件" } },
    { name: "-a", description: "Allow all users to read" },
    { name: "-w", description: "Allow all users to write" },
    { name: "-g", description: "Run in the foreground" },
    { name: "-v", description: "Output feedback" },
    { name: "-d", description: "Debug mode" },
  ],
};
