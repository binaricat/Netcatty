// Generated from linux-command reference docs; Linux-only.
export default {
  name: "iptraf",
  description: "Monitor network interface traffic in real time",
  options: [
    { name: "-i", description: "Immediately start IP traffic monitoring on the specified network interface.", args: { name: "interface" } },
    { name: "-g", description: "Immediately generate summary status information for network interfaces." },
    { name: "-d", description: "Immediately start detailed network traffic monitoring on the specified interface.", args: { name: "interface" } },
    { name: "-s", description: "Immediately start monitoring TCP and UDP traffic on the specified interface.", args: { name: "interface" } },
    { name: "-z", description: "Show packet counts on the specified interface.", args: { name: "interface" } },
    { name: "-l", description: "Immediately monitor LAN workstation information on the specified interface.", args: { name: "interface" } },
    { name: "-t", description: "Specify how long iptraf monitors.", args: { name: "time" } },
    { name: "-B", description: "Redirect standard output to /dev/null, close standard input, and run the program as a background process." },
    { name: "-f", description: "Clear all counters." },
    { name: "-h", description: "Display help information." },
  ],
};
