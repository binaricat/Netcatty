// Generated from linux-command reference docs; Linux-only.
export default {
  name: "rcp",
  description: "Make file copying between two Linux hosts simpler",
  options: [
    { name: "-p", description: "Preserve the attributes of the source file or directory, including owner, group, permissions, and time" },
    { name: "-r", description: "Process recursively, including the files and subdirectories under the specified directory" },
    { name: "-x", description: "Encrypt all information transmitted between the two Linux hosts" },
    { name: "-D", description: "Specify the port number of the remote server", args: { name: "port" } },
  ],
};
