// Generated from linux-command reference docs; Linux-only.
export default {
  name: "sendmail",
  description: "A well-known email server",
  options: [
    { name: "-bd", description: "Run the command as a daemon" },
    { name: "-bD", description: "Run in the foreground" },
    { name: "-bi", description: "Initialize the alias database" },
    { name: "-bm", description: "Deliver email in the usual manner" },
    { name: "-bp", description: "Display the mail sending queue" },
    { name: "-C", description: "Specify the configuration file", args: { name: "配置文件" } },
    { name: "-D", description: "Save debug output to a log file instead of displaying it on standard output", args: { name: "日志文件" } },
    { name: "-F", description: "Specify the full name of the mail sender", args: { name: "全名" } },
    { name: "-n", description: "Disable the mail alias feature" },
    { name: "-f", description: "Specify the sender's name", args: { name: "名字" } },
    { name: "-q", description: "Set the interval for processing queued mail", args: { name: "间隔" } },
  ],
};
