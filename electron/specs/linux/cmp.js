// Generated from linux-command reference docs; Linux-only.
export default {
  name: "cmp",
  description: "Compare two files to see whether they differ",
  options: [
    { name: ["-c","--print-chars"], description: "Besides the decimal byte values at the difference, also display the corresponding characters" },
    { name: ["-i","--ignore-initial"], description: "Specify the number of initial characters to ignore", args: { name: "字符数目" } },
    { name: ["-l","--verbose"], description: "Mark all differing places" },
    { name: ["-s","--quiet","--silent"], description: "Suppress error messages" },
    { name: ["-v","--version"], description: "Display version information" },
    { name: "--help", description: "Show online help" },
  ],
};
