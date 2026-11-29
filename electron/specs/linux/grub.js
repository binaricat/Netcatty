// Generated from linux-command reference docs; Linux-only.
export default {
  name: "grub",
  description: "Command-line shell tool for the GRUB multiboot boot loader",
  options: [
    { name: "--batch", description: "Enable batch mode" },
    { name: "--boot-drive", description: "Specify the boot drive for stage2", args: { name: "驱动器" } },
    { name: "--config-file", description: "Specify the configuration file for stage2", args: { name: "配置文件" } },
    { name: "--device-map", description: "Specify the device map file", args: { name: "文件" } },
    { name: "--help", description: "Display help information" },
    { name: "--install-partition", description: "Specify the install partition for stage2", args: { name: "分区" } },
    { name: "--no-config-file", description: "Do not use a configuration file" },
    { name: "--no-pager", description: "Do not use the internal pager" },
    { name: "--preset-menu", description: "Use the preset menu" },
    { name: "--probe-second-floppy", description: "Probe for a second floppy drive" },
    { name: "--read-only", description: "Read-only mode" },
  ],
};
