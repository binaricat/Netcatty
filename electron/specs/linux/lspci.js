// Generated from linux-command reference docs; Linux-only.
export default {
  name: "lspci",
  description: "Display all PCI bus information on the current host",
  options: [
    { name: "-n", description: "Show PCI vendor and device codes numerically" },
    { name: "-t", description: "Show the PCI device hierarchy as a tree, including all buses, bridges, devices and their links" },
    { name: "-b", description: "Show a bus-centric view" },
    { name: "-d", description: "Show only information for the given vendor and device" },
    { name: "-s", description: "Show only devices on the given bus and slot and their function blocks" },
    { name: "-i", description: "Use the given PCI ID list file instead of the default one" },
    { name: "-m", description: "Show PCI device information in machine-readable form" },
  ],
};
