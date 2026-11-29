// Generated from linux-command reference docs; Linux-only.
export default {
  name: "lastlog",
  description: "Show the latest login information for all users on the system",
  options: [
    { name: "-b", description: "Show login information older than the specified number of days", args: { name: "天数" } },
    { name: "-h", description: "Display help information" },
    { name: "-t", description: "Show login information from within the specified number of days", args: { name: "天数" } },
    { name: "-u", description: "Show the most recent login information for the specified user", args: { name: "用户名" } },
  ],
};
