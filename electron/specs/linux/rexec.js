// Generated from linux-command reference docs; Linux-only.
export default {
  name: "rexec",
  description: "Execute commands on a specified remote Linux host",
  options: [
    { name: "-a", description: "Treat remote standard error the same as standard output; arbitrary signals cannot be sent to the remote process" },
    { name: "-l", description: "Specify the user name for connecting to the remote rexec server", args: { name: "用户名" } },
    { name: "-p", description: "Specify the password for connecting to the remote rexec server", args: { name: "密码" } },
    { name: "-n", description: "Explicitly prompt for the user name and password" },
  ],
};
