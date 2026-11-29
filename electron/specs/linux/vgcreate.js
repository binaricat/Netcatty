// Generated from linux-command reference docs; Linux-only.
export default {
  name: "vgcreate",
  description: "Create LVM volume groups",
  options: [
    { name: "-l", description: "Maximum number of logical volumes allowed in the volume group", args: { name: "最大逻辑卷数" } },
    { name: "-p", description: "Maximum number of physical volumes allowed in the volume group", args: { name: "最大物理卷数" } },
    { name: "-s", description: "PE size of the physical volumes in the volume group", args: { name: "PE大小" } },
  ],
};
