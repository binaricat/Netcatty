// Generated from linux-command reference docs; Linux-only.
export default {
  name: "arpwatch",
  description: "Monitor ARP records on the network",
  options: [
    { name: "-d", description: "Start in debugging mode" },
    { name: "-f", description: "Set the file for storing ARP records; default is /var/arpwatch/arp.dat", args: { name: "记录文件" } },
    { name: "-i", description: "Specify the interface to listen for ARP on; default is eth0", args: { name: "接口" } },
    { name: "-r", description: "Read ARP records from the specified file instead of listening on the network", args: { name: "记录文件" } },
  ],
};
