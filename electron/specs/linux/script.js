// Generated from linux-command reference docs; Linux-only.
export default {
  name: "script",
  description: "Record all operations of a terminal session",
  options: [
    { name: ["-a","--append"], description: "Append terminal session data to the file, preserving the original file content" },
    { name: ["-c","--command"], description: "Run only command without opening an interactive terminal; equivalent to starting script, running command, then exiting", args: { name: "command" } },
    { name: ["-e","--return"], description: "Return the exit status code of the child process" },
    { name: ["-f","--flush"], description: "Flush to the log file immediately each time the terminal content changes" },
    { name: "--force", description: "Allow the default terminal data file to be a symbolic link" },
    { name: ["-o","--output-limit"], description: "Limit the size of the terminal data file and timing log file; exit the child process when the limit is reached", args: { name: "size" } },
    { name: ["-q","--quiet"], description: "Quiet mode; show no messages when starting and exiting script" },
    { name: ["-t","--timing"], description: "Write timing log information to standard error (stderr) or a file", args: { name: "file" } },
    { name: ["-V","--version"], description: "Display version information and exit" },
    { name: ["-h","--help"], description: "Display help text and exit" },
  ],
};
