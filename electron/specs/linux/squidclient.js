// Generated from linux-command reference docs; Linux-only.
export default {
  name: "squidclient",
  description: "Client management tool for a Squid server, used to view its running details and manage it",
  options: [
    { name: "-a", description: "Do not include the accept:header" },
    { name: "-r", description: "Force the cache to reload the URL" },
    { name: "-s", description: "Quiet mode; do not output information to standard output" },
    { name: "-h", description: "Fetch the URL from the specified host", args: { name: "host" } },
    { name: "-l", description: "Bind to the specified local IP address", args: { name: "ip" } },
    { name: "-p", description: "Port number, default 3128", args: { name: "port" } },
    { name: "-m", description: "Specify the method used to send the request", args: { name: "method" } },
    { name: "-u", description: "Username for proxy authentication", args: { name: "username" } },
  ],
};
