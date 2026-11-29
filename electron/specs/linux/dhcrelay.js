// Generated from linux-command reference docs; Linux-only.
export default {
  name: "dhcrelay",
  description: "Use the dhcrelay command to relay DHCP and BOOTP requests",
  options: [
    { name: "-c", description: "When forwarding packets, discard those that have reached the maximum hop count; default 10, maximum 255", args: { name: "跳数" } },
    { name: "-4", description: "Run as a DHCPv4/BOOTP relay agent; this is the default operation mode" },
    { name: "-6", description: "Run as a DHCPv6 relay agent" },
    { name: "-q", description: "Quiet mode" },
    { name: "-p", description: "Listening and sending port; default 67 for DHCPv4/BOOTP and 547 for DHCPv6", args: { name: "端口" } },
    { name: "-A", description: "Specify the maximum packet size sent to the DHCP server", args: { name: "长度" } },
    { name: "-d", description: "Force dhcrelay to run as a foreground process" },
  ],
};
