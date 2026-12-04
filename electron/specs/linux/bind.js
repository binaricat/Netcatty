// Generated from linux-command reference docs; Linux-only.
export default {
  name: "bind",
  description: "Display or set the functions associated with keyboard keys.",
  options: [
    { name: "-d", description: "Display the contents of the key bindings" },
    { name: "-f", description: "Load the specified key binding configuration file", args: { name: "按键配置文件" } },
    { name: "-l", description: "List all functions" },
    { name: "-m", description: "Specify the key binding", args: { name: "按键配置" } },
    { name: "-q", description: "Show the keys bound to the specified function", args: { name: "功能" } },
    { name: "-v", description: "List the current key bindings and their functions" },
  ],
};
