// Generated from linux-command reference docs; Linux-only.
export default {
  name: "fuser",
  description: "Identify processes using files or file structures",
  options: [
    { name: "-a", description: "Display all files specified on the command line" },
    { name: "-k", description: "Kill all processes accessing the specified file" },
    { name: "-i", description: "Ask the user for confirmation before killing processes" },
    { name: "-l", description: "List all known signal names" },
    { name: "-m", description: "Specify a mounted file system or a mounted block device" },
    { name: "-n", description: "Select a different name space" },
    { name: "-u", description: "Display the user name after each process" },
  ],
};
