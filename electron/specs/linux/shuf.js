// Generated from linux-command reference docs; Linux-only.
export default {
  name: "shuf",
  description: "Generate random permutations",
  options: [
    { name: ["-e","--echo"], description: "Treat each ARG as an input line" },
    { name: ["-i","--input-range"], description: "Treat each number from LO to HI as an input line", args: { name: "LO-HI" } },
    { name: ["-n","--head-count"], description: "Output only the first COUNT lines", args: { name: "COUNT" } },
    { name: ["-o","--output"], description: "Write the result to FILE instead of standard output", args: { name: "FILE" } },
    { name: "--random-source", description: "Use the contents of FILE as the random data source", args: { name: "FILE" } },
    { name: ["-r","--repeat"], description: "Output lines may be repeated" },
    { name: ["-z","--zero-terminated"], description: "Line delimiter is NUL instead of the default newline" },
    { name: "--help", description: "Display help information and exit" },
    { name: "--version", description: "Output version information and exit" },
  ],
};
