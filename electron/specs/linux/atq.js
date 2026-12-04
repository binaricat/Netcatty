// Generated from linux-command reference docs; Linux-only.
export default {
  name: "atq",
  description: "List the at task list of the current user",
  options: [
    { name: "-V", description: "Display the version number" },
    { name: "-q", description: "Query the tasks in the specified queue", args: { name: "queue" } },
  ],
};
