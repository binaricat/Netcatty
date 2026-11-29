// Generated from linux-command reference docs; Linux-only.
export default {
  name: "unexpand",
  description: "Convert whitespace characters in files to tab characters",
  options: [
    { name: ["-a","--all"], description: "Convert all whitespace characters in the file" },
    { name: "--first-only", description: "Convert only leading whitespace characters" },
    { name: "-t", description: "Specify the number of characters N (an integer) that a TAB represents; the default N is 8", args: { name: "N" } },
  ],
};
