// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ping6",
  description: "Test network connectivity between hosts (IPv6)",
  options: [
    { name: "-a", description: "Generate an ICMPv6 Node Information node address query", args: { name: "addrtype" } },
    { name: "-b", description: "Set the socket buffer size", args: { name: "bufsiz" } },
    { name: "-c", description: "Stop after sending (and receiving) ECHO_RESPONSE packets", args: { name: "count" } },
    { name: "-h", description: "Set the IPv6 hop limit", args: { name: "hoplimit" } },
    { name: "-I", description: "Source packets with the given interface address", args: { name: "interface" } },
    { name: "-i", description: "Wait the given number of seconds between sending each packet; the default is 1 second", args: { name: "wait" } },
    { name: "-p", description: "policy specifies the IPsec policy to use for probing", args: { name: "policy" } },
  ],
};
