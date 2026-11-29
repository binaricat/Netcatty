// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ftptop",
  description: "Connection status of the proftpd server",
  options: [
    { name: "-D", description: "Filter sessions that are downloading" },
    { name: "-S", description: "Show only the connection status of the specified virtual host", args: { name: "host" } },
    { name: "-d", description: "Specify the screen refresh interval", args: { name: "seconds" } },
  ],
};
