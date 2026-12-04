// Generated from linux-command reference docs; Linux-only.
export default {
  name: "mysqldump",
  description: "Backup tool for MySQL databases",
  options: [
    { name: "--add-drop-table", description: "Add a drop-table statement before each create-table statement" },
    { name: "--add-locks", description: "Lock database tables while backing them up" },
    { name: "--all-databases", description: "Back up all databases on the MySQL server" },
    { name: "--comments", description: "Add comment information" },
    { name: "--compact", description: "Compact mode that produces less output" },
    { name: "--complete-insert", description: "Output complete insert statements" },
    { name: "--databases", description: "Specify the databases to back up", args: { name: "数据库名" } },
    { name: "--default-character-set", description: "Specify the default character set", args: { name: "字符集" } },
    { name: "--force", description: "Continue the backup even when errors occur" },
    { name: "--host", description: "Specify the server hosting the database to back up", args: { name: "服务器" } },
    { name: "--lock-tables", description: "Lock all database tables before backing up" },
    { name: "--no-create-db", description: "Do not generate create-database statements" },
    { name: "--no-create-info", description: "Do not generate create-table statements" },
    { name: "--password", description: "Password for connecting to the MySQL server", args: { name: "密码" } },
    { name: "--port", description: "Port number of the MySQL server", args: { name: "端口号" } },
    { name: "--user", description: "User name for connecting to the MySQL server", args: { name: "用户名" } },
    { name: "--skip-lock-tables", description: "Export without locking tables" },
  ],
};
