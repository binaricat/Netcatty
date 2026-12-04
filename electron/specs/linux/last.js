// Generated from linux-command reference docs; Linux-only.
export default {
  name: "last",
  description: "List information about users who are currently or were recently logged in",
  options: [
    { name: "-a", description: "Display the hostname or IP address the user logged in from on the last line" },
    { name: "-d", description: "Translate IP addresses into hostnames" },
    { name: "-f", description: "Specify the record file", args: { name: "记录文件" } },
    { name: "-n", description: "Set the number of lines to display", args: { name: "显示列数" } },
    { name: "-R", description: "Do not display the hostname or IP address the user logged in from" },
    { name: "-x", description: "Display system shutdown, reboot, and runlevel change entries" },
  ],
};
