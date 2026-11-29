// Generated from linux-command reference docs; Linux-only.
export default {
  name: "at",
  description: "Execute a task at a specified time",
  options: [
    { name: "-f", description: "Specify the task file containing the specific commands", args: { name: "file" } },
    { name: "-q", description: "Specify the queue name for the new task", args: { name: "queue" } },
    { name: "-l", description: "Display the list of pending tasks" },
    { name: "-d", description: "Delete the specified pending task" },
    { name: "-m", description: "Send the user an E-mail after the task completes" },
  ],
};
