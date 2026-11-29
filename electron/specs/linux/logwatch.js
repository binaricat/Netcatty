// Generated from linux-command reference docs; Linux-only.
export default {
  name: "logwatch",
  description: "A customizable and pluggable log monitoring system",
  options: [
    { name: "--detail", description: "Specify the level of detail of the log report", args: { name: "报告详细程度" } },
    { name: "--logfile", description: "Process only the specified log file", args: { name: "日志文件" } },
    { name: "--service", description: "Process only the log files of the specified service", args: { name: "服务名" } },
    { name: "--print", description: "Print the result to standard output" },
    { name: "--mailto", description: "Send the result to the specified email address", args: { name: "邮件地址" } },
    { name: "--range", description: "Specify the date range of the logs to process", args: { name: "日期范围" } },
    { name: "--archives", description: "Process archived log files" },
    { name: "--debug", description: "Debug mode", args: { name: "调试等级" } },
    { name: "--save", description: "Save the result to the specified file instead of displaying it or sending it to an email address", args: { name: "文件名" } },
    { name: "--logdir", description: "Specify the directory in which to look for log files instead of the default log directory", args: { name: "目录" } },
    { name: "--hostname", description: "Specify the hostname used in the log report instead of the system default hostname", args: { name: "主机名" } },
    { name: "--numeric", description: "Show IP addresses instead of hostnames in the report" },
    { name: "--help", description: "Display help information for the command" },
  ],
};
