// Generated from linux-command reference docs; Linux-only.
export default {
  name: "pvcreate",
  description: "Initialize a physical disk partition as a physical volume",
  options: [
    { name: "-f", description: "Force creation of the physical volume without user confirmation" },
    { name: "-u", description: "Specify the UUID of the device", args: { name: "uuid" } },
    { name: "-y", description: "Answer \"yes\" to all questions" },
    { name: "-Z", description: "Whether to use the first 4 sectors" },
  ],
};
