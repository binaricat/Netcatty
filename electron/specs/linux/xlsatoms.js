// Generated from linux-command reference docs; Linux-only.
export default {
  name: "xlsatoms",
  description: "List all atoms defined inside the X server",
  options: [
    { name: "-display", description: "Specify the display number to connect to on the X server, starting from \"0\" and increasing", args: { name: "显示器编号" } },
    { name: "-format", description: "Set the list format for the atom listing; control characters can be used to change the display style", args: { name: "输出格式" } },
    { name: "-name", description: "List the specified atom", args: { name: "成分名称" } },
    { name: "-range", description: "Set the range of the atom listing", args: { name: "列表范围" } },
  ],
};
