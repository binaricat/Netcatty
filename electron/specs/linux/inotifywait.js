// Generated from linux-command reference docs; Linux-only.
export default {
  name: "inotifywait",
  description: "Asynchronous file system monitoring mechanism",
  options: [
    { name: "-m", description: "Keep monitoring for changes continuously." },
    { name: "-r", description: "Watch directories recursively." },
    { name: "-q", description: "Reduce redundant output and print only the information needed." },
    { name: "-e", description: "Specify the list of events to monitor.", args: { name: "事件列表" } },
    { name: "--timefmt", description: "Specify the output format for timestamps.", args: { name: "时间格式" } },
    { name: "--format", description: "Specify the detailed information to output for file changes.", args: { name: "格式" } },
  ],
};
