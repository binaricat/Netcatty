// Generated from linux-command reference docs; Linux-only.
export default {
  name: "jed",
  description: "An editor mainly used for editing code",
  options: [
    { name: "-2", description: "Show two editing windows, one above the other" },
    { name: "-batch", description: "Run in batch mode" },
    { name: "-f", description: "Execute a Slang function", args: { name: "函数" } },
    { name: "-g", description: "Move to the specified line number in the buffer", args: { name: "行数" } },
    { name: "-i", description: "Load the specified file into a buffer", args: { name: "文件" } },
    { name: "-n", description: "Do not load the jed.rc configuration file" },
    { name: "-s", description: "Search for and move to the specified string", args: { name: "字符串" } },
  ],
};
