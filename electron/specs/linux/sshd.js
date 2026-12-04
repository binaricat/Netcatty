// Generated from linux-command reference docs; Linux-only.
export default {
  name: "sshd",
  description: "The server daemon in the OpenSSH software suite",
  options: [
    { name: "-4", description: "Force the use of IPv4 addresses" },
    { name: "-6", description: "Force the use of IPv6 addresses" },
    { name: "-D", description: "Run the server as a background daemon" },
    { name: "-d", description: "Debug mode" },
    { name: "-e", description: "Send errors to standard error instead of the system log" },
    { name: "-f", description: "Specify the server configuration file", args: { name: "file" } },
    { name: "-g", description: "Set the login grace time; the server disconnects a client that fails to authenticate in time", args: { name: "time" } },
    { name: "-h", description: "Specify the host key file to read", args: { name: "file" } },
    { name: "-i", description: "Run ssh in inetd mode" },
    { name: "-o", description: "Specify ssh configuration options", args: { name: "option" } },
    { name: "-p", description: "Quiet mode; write no information to the log" },
    { name: "-t", description: "Test mode" },
  ],
};
