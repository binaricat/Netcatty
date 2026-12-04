// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ifconfig",
  description: "Configure and display network parameters of Linux network interfaces",
  options: [
    { name: "-broadcast", description: "Treat packets sent to the specified address as broadcast packets", args: { name: "地址" } },
    { name: "-pointopoint", description: "Establish a direct connection with the network device at the specified address; this mode provides confidentiality", args: { name: "地址" } },
    { name: "-promisc", description: "Disable or enable promiscuous mode on the specified network device" },
    { name: "-a", description: "Display all configured network interfaces, whether active or not" },
    { name: "-arp", description: "Disable ARP on the specified interface" },
  ],
};
