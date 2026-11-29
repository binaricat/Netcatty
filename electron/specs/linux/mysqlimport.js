// Generated from linux-command reference docs; Linux-only.
export default {
  name: "mysqlimport",
  description: "Import data into a MySQL server from the command line",
  options: [
    { name: "-D", description: "Empty the table before importing data" },
    { name: "-f", description: "Continue processing the remaining operations when an error occurs" },
    { name: "-h", description: "IP address or host name of the MySQL server", args: { name: "IP地址或主机名" } },
    { name: "-u", description: "User name for connecting to the MySQL server", args: { name: "用户名" } },
    { name: "-p", description: "Password for connecting to the MySQL server", args: { name: "密码" } },
  ],
};
