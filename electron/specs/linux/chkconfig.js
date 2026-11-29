// Generated from linux-command reference docs; Linux-only.
export default {
  name: "chkconfig",
  description: "Check or set the various system services",
  options: [
    { name: "--add", description: "Add the specified system service so chkconfig manages it, adding related data to the system startup files" },
    { name: "--del", description: "Remove the specified system service from chkconfig management and delete related data from the system startup files" },
    { name: "--level", description: "Specify the run levels in which the system service is enabled or disabled", args: { name: "等级代号" } },
  ],
};
