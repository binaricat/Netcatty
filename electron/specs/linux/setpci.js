// Generated from linux-command reference docs; Linux-only.
export default {
  name: "setpci",
  description: "Tool for querying and configuring PCI devices",
  options: [
    { name: "-v", description: "Show detailed information about command execution" },
    { name: "-f", description: "Show no information when there is no operation to perform" },
    { name: "-D", description: "Test mode; do not actually write configuration values to registers" },
    { name: "-d", description: "Only show information for the given vendor and device", args: { name: "vendor:device" } },
    { name: "-s", description: "Only show information for devices on the specified bus and slot, or for functions on a device", args: { name: "device" } },
  ],
};
