// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ifstat",
  description: "Display traffic statistics for network interfaces",
  options: [
    { name: "-l", description: "Monitor the loopback interface (lo); by default only active non-loopback interfaces are monitored" },
    { name: "-a", description: "Monitor status information for all detectable network interfaces" },
    { name: "-z", description: "Hide interfaces with no traffic, such as interfaces that are up but unused" },
    { name: "-i", description: "Specify the interface to monitor; followed by an interface name", args: { name: "接口名" } },
    { name: "-s", description: "Equivalent to adding “-d snmp:[comm@][#]host[/nn]”; query a remote host via SNMP" },
    { name: "-h", description: "Display brief help information" },
    { name: "-n", description: "Disable the periodic header; without -n, interface names are repeated periodically" },
    { name: "-t", description: "Add a timestamp at the beginning of each line" },
    { name: "-T", description: "Report total bandwidth of all monitored interfaces; the last total column sums in and out traffic" },
    { name: "-w", description: "Use the specified column width instead of auto-widening to fit interface names", args: { name: "列宽" } },
    { name: "-W", description: "Wrap lines automatically when content is wider than the terminal window" },
    { name: "-S", description: "Keep updating status on the same line without scrolling or wrapping" },
    { name: "-b", description: "Display bandwidth in kbits/s instead of kbytes/s" },
    { name: "-q", description: "Quiet mode; suppress warning messages" },
    { name: "-v", description: "Display version information" },
    { name: "-d", description: "Specify a driver to collect status information", args: { name: "驱动" } },
  ],
};
