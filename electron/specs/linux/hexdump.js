// Generated from linux-command reference docs; Linux-only.
export default {
  name: "hexdump",
  description: "Display files in hexadecimal format",
  options: [
    { name: "-n", description: "Format only the first length bytes of the input file", args: { name: "length" } },
    { name: "-C", description: "Output canonical hexadecimal and ASCII" },
    { name: "-b", description: "Display single-byte octal" },
    { name: "-c", description: "Display single-byte characters" },
    { name: "-d", description: "Display two-byte decimal" },
    { name: "-o", description: "Display two-byte octal" },
    { name: "-x", description: "Display two-byte hexadecimal" },
    { name: "-s", description: "Start output from the given offset", args: { name: "offset" } },
    { name: "-e", description: "Specify a format string enclosed in single quotes", args: { name: "format" } },
  ],
};
