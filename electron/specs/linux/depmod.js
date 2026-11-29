// Generated from linux-command reference docs; Linux-only.
export default {
  name: "depmod",
  description: "Analyze the dependencies of loadable modules",
  options: [
    { name: ["-a","--all"], description: "Analyze all available modules" },
    { name: "-d", description: "Run in debug mode" },
    { name: "-e", description: "Output unresolved symbols" },
    { name: "-i", description: "Do not check the version of the symbol table" },
    { name: "-m", description: "Use the specified symbol table file", args: { name: "文件" } },
    { name: ["-s","--system-log"], description: "Log errors in the system log" },
    { name: ["-v","--verbose"], description: "Display detailed information while running" },
    { name: ["-V","--version"], description: "Display version information" },
    { name: "--help", description: "Display help" },
  ],
};
