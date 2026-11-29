// Generated from linux-command reference docs; Linux-only.
export default {
  name: "unrar",
  description: "Decompress rar files; extract files from rar archives",
  options: [
    { name: "-av-", description: "Disable authenticity verification check" },
    { name: "-c-", description: "Disable comment display" },
    { name: "-f", description: "Refresh files" },
    { name: "-kb", description: "Keep broken extracted files" },
    { name: "-ierr", description: "Send all messages to stderr" },
    { name: "-inul", description: "Disable all messages" },
    { name: "-o-", description: "Do not overwrite existing files" },
    { name: "-p", description: "Set password", args: { name: "password" } },
    { name: "-p-", description: "Do not query for a password" },
    { name: "-r", description: "Recurse into subdirectories" },
    { name: "-u", description: "Update files" },
    { name: "-v", description: "List all volumes" },
    { name: "-x", description: "Exclude the specified file; `-x@<list>` reads names from a list file and `-x@` reads them from stdin", args: { name: "file" } },
    { name: "-y", description: "Assume yes to all queries" },
  ],
};
