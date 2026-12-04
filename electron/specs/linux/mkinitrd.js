// Generated from linux-command reference docs; Linux-only.
export default {
  name: "mkinitrd",
  description: "Create an image file to be loaded as a ramdisk",
  options: [
    { name: "-f", description: "Overwrite the existing file if the specified image file name already exists" },
    { name: "-v", description: "Display detailed information during execution" },
    { name: "--omit-scsi-modules", description: "Do not load SCSI modules" },
    { name: "--preload", description: "Specify a module to preload", args: { name: "模块名称" } },
    { name: "--with", description: "Specify a module to load", args: { name: "模块名称" } },
    { name: "--version", description: "Display version information" },
  ],
};
