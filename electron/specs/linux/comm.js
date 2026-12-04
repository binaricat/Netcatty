// Generated from linux-command reference docs; Linux-only.
export default {
  name: "comm",
  description: "Compare two sorted files line by line",
  options: [
    { name: "-1", description: "Do not output column 1" },
    { name: "-2", description: "Do not output column 2" },
    { name: "-3", description: "Do not output column 3" },
    { name: "--check-order", description: "Check that input lines are correctly sorted, even if all input lines are pairable" },
    { name: "--nocheck-order", description: "Do not check that input lines are correctly sorted" },
    { name: "--output-delimiter", description: "Use STR as the delimiter between output columns instead of the default TAB", args: { name: "STR" } },
    { name: "--total", description: "Additionally output a fourth column with a summary" },
    { name: ["-z","--zero-terminated"], description: "Set the line terminator to NUL instead of a newline" },
    { name: "--help", description: "Display help information and exit" },
    { name: "--version", description: "Display version information and exit" },
  ],
};
