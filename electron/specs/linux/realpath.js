// Generated from linux-command reference docs; Linux-only.
export default {
  name: "realpath",
  description: "Resolve and normalize file paths, returning the absolute path",
  options: [
    { name: ["-e","--canonicalize-existing"], description: "Output the result only when all components of the path exist" },
    { name: ["-m","--canonicalize-missing"], description: "Output a normalized path even if some components of the path do not exist" },
    { name: ["-L","--logical"], description: "Resolve symbolic links logically (default)" },
    { name: ["-P","--physical"], description: "Resolve symbolic links physically" },
    { name: ["-q","--quiet"], description: "Quiet mode; do not output error messages" },
    { name: ["-s","--strip"], description: "Remove trailing slashes from the path" },
    { name: "--relative-to", description: "Output the path relative to DIR", args: { name: "DIR" } },
    { name: "--relative-base", description: "Output the path relative to DIR when possible", args: { name: "DIR" } },
    { name: "--help", description: "Display help information" },
    { name: "--version", description: "Display version information" },
  ],
};
