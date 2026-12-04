// Generated from linux-command reference docs; Linux-only.
export default {
  name: "dhcpd",
  description: "Run a DHCP server",
  options: [
    { name: "-p", description: "Specify the port that dhcpd listens on", args: { name: "端口" } },
    { name: "-f", description: "Run dhcpd as a foreground process" },
    { name: "-d", description: "Enable debug mode" },
    { name: "-q", description: "Do not display the copyright message at startup" },
    { name: "-t", description: "Simply test whether the configuration file syntax is correct without attempting any network operations" },
    { name: "-T", description: "Can be used to test the lease database file" },
    { name: "-4", description: "Run the DHCP server" },
    { name: "-6", description: "Run the DHCPv6 server" },
    { name: "-s", description: "Specify the server to which replies are sent", args: { name: "服务器" } },
    { name: "-cf", description: "Specify the configuration file", args: { name: "配置文件" } },
    { name: "-lf", description: "Specify the lease file", args: { name: "租约文件" } },
    { name: "-pf", description: "Specify the PID file", args: { name: "PID文件" } },
    { name: "-tf", description: "Specify the file that records the entire startup state of the DHCP server", args: { name: "跟踪输出文件" } },
  ],
};
