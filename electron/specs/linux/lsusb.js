// Generated from linux-command reference docs; Linux-only.
export default {
  name: "lsusb",
  description: "Display information about the USB devices on this machine",
  options: [
    { name: "-v", description: "Show detailed information about USB devices" },
    { name: "-s", description: "Show only devices on the specified bus and/or device number", args: { name: "总线：设备号" } },
    { name: "-d", description: "Show only devices with the specified vendor and product ID", args: { name: "厂商：产品" } },
    { name: "-t", description: "Show the USB device hierarchy as a tree" },
    { name: "-V", description: "Show version information for the command" },
  ],
};
