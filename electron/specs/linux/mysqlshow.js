// Generated from linux-command reference docs; Linux-only.
export default {
  name: "mysqlshow",
  description: "Display database-related information in MySQL",
  options: [
    { name: "-h", description: "IP address or host name of the MySQL server", args: { name: "IP地址或主机名" } },
    { name: "-u", description: "User name for connecting to the MySQL server", args: { name: "用户名" } },
    { name: "-p", description: "Password for connecting to the MySQL server", args: { name: "密码" } },
    { name: "--count", description: "Show the number of rows in each table" },
    { name: "-k", description: "Show table indexes" },
    { name: "-t", description: "Show table types" },
    { name: "-i", description: "Show additional table information" },
  ],
};
