// Generated from linux-command reference docs; Linux-only.
export default {
  name: "rlogin",
  description: "Log in to a remote Linux host from the current terminal",
  options: [
    { name: "-8", description: "Allow 8-bit character data input" },
    { name: "-e", description: "Set the escape character", args: { name: "脱离字符" } },
    { name: "-E", description: "Filter out the escape character" },
    { name: "-l", description: "Specify the user name for logging in to the remote host", args: { name: "用户名称" } },
    { name: "-L", description: "Use litout mode for the remote login session" },
  ],
};
