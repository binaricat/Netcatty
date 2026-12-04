// Generated from linux-command reference docs; Linux-only.
export default {
  name: "sshpass",
  description: "Non-interactive SSH login tool",
  options: [
    { name: "-f", description: "Read the password from a file", args: { name: "file" } },
    { name: "-d", description: "Use the given number as a file descriptor to read the password", args: { name: "fd" } },
    { name: "-p", description: "Provide the password as an argument (not secure)", args: { name: "password" } },
    { name: "-e", description: "Pass the password via the SSHPASS environment variable" },
    { name: "-P", description: "The string sshpass searches for to detect the password prompt", args: { name: "prompt" } },
    { name: "-v", description: "Show verbose information" },
    { name: "-h", description: "Display help information (this screen)" },
    { name: "-V", description: "Print version information" },
  ],
};
