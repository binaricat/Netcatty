// Generated from linux-command reference docs; Linux-only.
export default {
  name: "arping",
  description: "Test the network by sending ARP protocol packets",
  options: [
    { name: "-b", description: "Send Ethernet broadcast frames (FFFFFFFFFFFF); start with the broadcast address, then use unicast after a reply" },
    { name: "-q", description: "Quiet output; display no information" },
    { name: "-f", description: "Exit after receiving the first reply packet" },
    { name: "-w", description: "Set the timeout in seconds; exit if a full response is not received by then", args: { name: "timeout" } },
    { name: "-c", description: "Stop after sending the given number of ARP requests; with the deadline option, wait for the same number of replies until timeout", args: { name: "count" } },
    { name: "-s", description: "Set the SPA field in sent ARP packets: 0.0.0.0 in DAD mode, the target address in Gratuitous ARP mode, otherwise from the routing table", args: { name: "source" } },
    { name: "-I", description: "Set the network interface to use", args: { name: "interface" } },
  ],
};
