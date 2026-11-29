// Generated from linux-command reference docs; Linux-only.
export default {
  name: "lvresize",
  description: "Resize an LVM logical volume",
  options: [
    { name: "-L", description: "Specify the size of the logical volume in k/K/m/M/g/G/t/T bytes", args: { name: "大小" } },
    { name: "-l", description: "Specify the size of the logical volume in logical extents (LEs)", args: { name: "LE数" } },
  ],
};
