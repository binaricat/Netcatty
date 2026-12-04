// Generated from linux-command reference docs; Linux-only.
export default {
  name: "pssh",
  description: "Batch management and execution",
  options: [
    { name: "--version", description: "Show the version" },
    { name: "--help", description: "Show help information" },
    { name: "-h", description: "Host file list, with each line in the format \"[user@]host[:port]\"", args: { name: "hostfile" } },
    { name: "-H", description: "Host string in the format \"[user@]host[:port]\"", args: { name: "host" } },
    { name: "-l", description: "Login username", args: { name: "user" } },
    { name: "-p", description: "Number of concurrent threads", args: { name: "num" } },
    { name: "-o", description: "Output file directory", args: { name: "dir" } },
    { name: "-e", description: "Error input file", args: { name: "file" } },
    { name: "-t", description: "Set the TIMEOUT; 0 means unlimited", args: { name: "timeout" } },
    { name: "-O", description: "SSH options", args: { name: "option" } },
    { name: "-v", description: "Verbose mode" },
    { name: "-A", description: "Manual password entry mode" },
    { name: "-x", description: "Extra command-line arguments, with whitespace, quotes, and backslashes handled", args: { name: "args" } },
    { name: "-X", description: "Extra command-line arguments in single-argument mode, same as -x", args: { name: "args" } },
    { name: "-i", description: "Output each server's internally processed information" },
    { name: "-P", description: "Print the information returned by the servers" },
  ],
};
