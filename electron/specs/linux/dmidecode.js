// Generated from linux-command reference docs; Linux-only.
export default {
  name: "dmidecode",
  description: "Obtain hardware-related information on a Linux system",
  options: [
    { name: "-d", description: "Read information from a device file (default: /dev/mem); the output is the same as the standard output without arguments", args: { name: "device" } },
    { name: "-h", description: "Display help information" },
    { name: "-s", description: "Show only the information of the specified DMI string", args: { name: "string" } },
    { name: "-t", description: "Show only the information of the specified entry type", args: { name: "type" } },
    { name: "-u", description: "Display the undecoded raw contents of the entries" },
    { name: "--dump-bin", description: "Dump the DMI data to a binary file", args: { name: "file" } },
    { name: "--from-dump", description: "Read DMI data from a binary file", args: { name: "file" } },
    { name: "-V", description: "Display version information" },
  ],
};
