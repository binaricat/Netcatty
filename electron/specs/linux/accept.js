// Generated from linux-command reference docs; Linux-only.
export default {
  name: "accept",
  description: "Instruct the print system to accept print jobs sent to the specified printer",
  options: [
    { name: "-E", description: "Force encryption when connecting to the server" },
    { name: "-U", description: "Specify the username to use when connecting to the server", args: { name: "username" } },
    { name: "-h", description: "Specify the server host name and port number to connect to", args: { name: "host[:port]" } },
  ],
};
