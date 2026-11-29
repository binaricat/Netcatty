// Generated from linux-command reference docs; Linux-only.
export default {
  name: "upsc",
  description: "Lightweight read-only client in Network UPS Tools for querying UPS status",
  options: [
    { name: "-l", description: "List each UPS on the specified host, one name per line; host defaults to localhost" },
    { name: "-L", description: "List each UPS on the specified host with its description (from ups.conf) after the name; host defaults to localhost" },
    { name: "-c", description: "List each client connected to the specified <ups>, one per line" },
    { name: "-V", description: "Show the version of the software" },
    { name: "-h", description: "Show help information" },
  ],
};
