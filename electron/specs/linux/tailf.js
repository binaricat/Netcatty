// Generated from linux-command reference docs; Linux-only.
export default {
  name: "tailf",
  description: "Display the last lines of a specified file on screen, typically to follow log file output",
  options: [
    { name: ["-n","--lines"], description: "Output the last few lines", args: { name: "NUMBER" } },
    { name: "-NUMBER", description: "Same as `-n NUMBER`" },
    { name: ["-V","--version"], description: "Output version information and exit" },
    { name: ["-h","--help"], description: "Display help and exit" },
  ],
};
