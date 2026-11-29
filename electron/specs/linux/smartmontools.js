// Generated from linux-command reference docs; Linux-only.
export default {
  name: "smartmontools",
  description: "A disk inspection tool implemented by controlling and managing the SMART technology of disks",
  options: [
    { name: "-i", description: "Display the identification information of the disk device", args: { name: "硬盘" } },
    { name: "-a", description: "Display all SMART information of the device", args: { name: "硬盘" } },
    { name: "-H", description: "Display the health information of the device", args: { name: "硬盘" } },
    { name: "-A", description: "Display vendor-specific SMART attributes and values of the device", args: { name: "硬盘" } },
  ],
};
