// Generated from linux-command reference docs; Linux-only.
export default {
  name: "xlsclients",
  description: "List the client applications on a display",
  options: [
    { name: "-a", description: "List client application information for all displays" },
    { name: "-display", description: "Specify the display number to connect to on the X server, starting from \"0\" and increasing", args: { name: "显示器编号" } },
    { name: "-l", description: "List in verbose format" },
    { name: "-m", description: "Set the maximum length of displayed command information, measured in characters", args: { name: "最大指令长度" } },
  ],
};
