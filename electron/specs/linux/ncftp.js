// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ncftp",
  description: "An enhanced FTP tool",
  options: [
    { name: "-u", description: "Specify the user name used to log in to the FTP server", args: { name: "用户名" } },
    { name: "-p", description: "Specify the password used to log in to the FTP server", args: { name: "密码" } },
    { name: "-P", description: "If the FTP server does not use the default TCP port 21, use this option to specify its port number", args: { name: "端口号" } },
    { name: "-m", description: "Try to create the directory at the target location before transferring (for directory uploads)" },
    { name: "-R", description: "Transfer subdirectories recursively" },
  ],
};
