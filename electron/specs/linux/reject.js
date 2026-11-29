// Generated from linux-command reference docs; Linux-only.
export default {
  name: "reject",
  description: "Instruct the print system to reject print jobs sent to the specified destination printer",
  options: [
    { name: "-E", description: "Force encryption when connecting to the server" },
    { name: "-U", description: "Specify the username used when connecting to the server", args: { name: "用户名" } },
    { name: "-h", description: "Specify the server name and port to connect to", args: { name: "服务器名:端口号" } },
    { name: "-r", description: "Specify the reason for rejecting print jobs", args: { name: "原因" } },
  ],
};
