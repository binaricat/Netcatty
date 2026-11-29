// Generated from linux-command reference docs; Linux-only.
export default {
  name: "rsh",
  description: "Connect to a remote host and execute commands",
  options: [
    { name: "-d", description: "Use Socket-level debugging" },
    { name: "-l", description: "Specify the user name for logging in to the remote host", args: { name: "用户名称" } },
    { name: "-n", description: "Direct input commands to the special device /dev/null" },
  ],
};
