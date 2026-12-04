// Generated from linux-command reference docs; Linux-only.
export default {
  name: "iptstate",
  description: "Display the working status of iptables",
  options: [
    { name: "-b", description: "Specify the sort order of the output information.", args: { name: "sort" } },
    { name: "-d", description: "Do not change the window size dynamically." },
    { name: "-f", description: "Filter out loopback traffic." },
    { name: "-l", description: "Resolve IP addresses to domain names." },
    { name: "-L", description: "Hide states related to DNS queries." },
    { name: "-r", description: "Specify the screen refresh rate.", args: { name: "rate" } },
    { name: "-R", description: "Sort in reverse order." },
    { name: "-s", description: "Run once and exit." },
    { name: "-t", description: "Show summary information." },
  ],
};
