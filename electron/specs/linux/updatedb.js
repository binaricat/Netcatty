// Generated from linux-command reference docs; Linux-only.
export default {
  name: "updatedb",
  description: "Create or update the database file required by the slocate command",
  options: [
    { name: "-o", description: "Ignore the default database file and use the specified slocate database file", args: { name: "文件" } },
    { name: "-U", description: "Update the slocate database for the specified directory", args: { name: "目录" } },
    { name: "-v", description: "Show the detailed execution process" },
  ],
};
