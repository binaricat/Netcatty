// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ssh-keyscan",
  description: "Utility for collecting host public keys",
  options: [
    { name: "-4", description: "Force the use of IPv4 addresses" },
    { name: "-6", description: "Force the use of IPv6 addresses" },
    { name: "-f", description: "Read the address list or name list from the specified file", args: { name: "file" } },
    { name: "-p", description: "Specify the port used to connect to remote hosts", args: { name: "port" } },
    { name: "-T", description: "Specify the timeout for connection attempts", args: { name: "timeout" } },
    { name: "-t", description: "Specify the type of key to create", args: { name: "type" } },
    { name: "-v", description: "Verbose mode; print debugging information" },
  ],
};
