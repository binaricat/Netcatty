// Generated from linux-command reference docs; Linux-only.
export default {
  name: "swapon",
  description: "Activate swap space on a Linux system",
  options: [
    { name: "-a", description: "Enable all devices configured as swap in /etc/fstab as swap areas" },
    { name: "-h", description: "Display help" },
    { name: "-p", description: "Specify the priority of the swap area", args: { name: "优先顺序" } },
    { name: "-s", description: "Display swap area usage" },
    { name: "-V", description: "Display version information" },
  ],
};
