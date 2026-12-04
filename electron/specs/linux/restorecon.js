// Generated from linux-command reference docs; Linux-only.
export default {
  name: "restorecon",
  description: "Restore SELinux file attributes, that is, restore the file security context",
  options: [
    { name: "-i", description: "Ignore files that do not exist" },
    { name: "-f", description: "Process the files recorded in the infilename file", args: { name: "infilename" } },
    { name: "-e", description: "Exclude the specified directory", args: { name: "directory" } },
    { name: ["-R","-r"], description: "Process directories recursively" },
    { name: "-n", description: "Do not change the file labels" },
    { name: "-o", description: "Save the list of files with incorrect labels to outfilename", args: { name: "outfilename" } },
    { name: "-v", description: "Show the process on the screen" },
    { name: "-F", description: "Force restoration of the file security context" },
  ],
};
