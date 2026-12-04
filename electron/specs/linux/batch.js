// Generated from linux-command reference docs; Linux-only.
export default {
  name: "batch",
  description: "Run scheduled tasks when the system is not busy.",
  options: [
    { name: "-f", description: "Specify the task file containing the commands", args: { name: "任务文件" } },
    { name: "-q", description: "Specify the queue name for the new task", args: { name: "队列名称" } },
    { name: "-m", description: "Send an email to the user after the task finishes" },
  ],
};
