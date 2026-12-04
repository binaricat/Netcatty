// Generated from linux-command reference docs; Linux-only.
export default {
  name: "arp",
  description: "Display and modify the IP-to-MAC translation table",
  options: [
    { name: "-a", description: "Display all entries in the ARP buffer", args: { name: "host" } },
    { name: "-H", description: "Specify the address type used by the arp command", args: { name: "type" } },
    { name: "-d", description: "Delete the ARP entry for the specified host from the ARP buffer", args: { name: "host" } },
    { name: "-D", description: "Use the hardware address of the specified interface" },
    { name: "-e", description: "Display ARP buffer entries in Linux display style" },
    { name: "-i", description: "Specify the network interface for operating the ARP buffer", args: { name: "interface" } },
    { name: "-s", description: "Set a static mapping between the specified host's IP address and MAC address", args: { name: "host MAC address" } },
    { name: "-n", description: "Display ARP buffer entries numerically" },
    { name: "-v", description: "Display verbose ARP buffer entries including statistics" },
    { name: "-f", description: "Set static IP-to-MAC address mappings for hosts", args: { name: "file" } },
  ],
};
