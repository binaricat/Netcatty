// Generated from linux-command reference docs; Linux-only.
export default {
  name: "renice",
  description: "Change the scheduling priority of running processes",
  options: [
    { name: "-g", description: "Specify the process group ID", args: { name: "进程组id" } },
    { name: "-p", description: "Change the priority of this program; this is the default option", args: { name: "程序识别码" } },
    { name: "-u", description: "Specify the username of the process owner", args: { name: "用户名" } },
  ],
};
