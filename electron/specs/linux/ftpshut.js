// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ftpshut",
  description: "Shut down the FTP server at a specified time",
  options: [
    { name: "-d", description: "Time to disconnect all FTP connections", args: { name: "分钟" } },
    { name: "-l", description: "Time to stop accepting FTP logins", args: { name: "分钟" } },
  ],
};
