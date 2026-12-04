// Generated from linux-command reference docs; Linux-only.
export default {
  name: "cancel",
  description: "Cancel existing print jobs",
  options: [
    { name: "-a", description: "Cancel all print jobs" },
    { name: "-E", description: "Force encryption when connecting to the server" },
    { name: "-U", description: "Specify the username used when connecting to the server", args: { name: "用户名" } },
    { name: "-u", description: "Specify the user that owns the print jobs", args: { name: "用户" } },
    { name: "-h", description: "Specify the server name and port to connect to", args: { name: "服务器名:端口号" } },
  ],
};
