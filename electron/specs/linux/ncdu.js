// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ncdu",
  description: "Interactive disk usage viewer that can be seen as an enhanced version of du",
  options: [
    { name: ["-h","--help"], description: "Show help information" },
    { name: ["-v","--version"], description: "Show the version number" },
    { name: "-x", description: "Restrict scanning to a single file system (do not cross mount points)" },
    { name: "-q", description: "Reduce screen refresh frequency (suitable for remote SSH)" },
    { name: "-o", description: "Export scan results to FILE in JSON format (requires 1.09+)", args: { name: "FILE" } },
    { name: "-f", description: "Load scan results from a JSON file (requires 1.09+)", args: { name: "FILE" } },
    { name: "--exclude", description: "Exclude files or directories matching the pattern", args: { name: "PATTERN" } },
    { name: "--exclude-from", description: "Read exclusion patterns from a file", args: { name: "FILE" } },
    { name: "--follow-symlinks", description: "Follow symbolic links" },
    { name: "--confirm-deletion", description: "Ask for confirmation when deleting files" },
  ],
};
