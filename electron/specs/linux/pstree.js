// Generated from linux-command reference docs; Linux-only.
export default {
  name: "pstree",
  description: "Show the derivation relationships between processes as a tree diagram",
  options: [
    { name: "-a", description: "Show the complete command line of each program, including path, arguments, or daemon indicators" },
    { name: "-c", description: "Do not use the compact notation" },
    { name: "-G", description: "Use VT100 terminal column drawing characters" },
    { name: "-h", description: "Highlight the currently executing program in the tree" },
    { name: "-H", description: "Similar to -h, but highlight the specified program", args: { name: "PID" } },
    { name: "-l", description: "Display the tree in long format" },
    { name: "-n", description: "Sort by process ID; the default is to sort by program name" },
    { name: "-p", description: "Show process IDs" },
    { name: "-u", description: "Show user names" },
    { name: "-U", description: "Use UTF-8 column drawing characters" },
    { name: "-V", description: "Show version information" },
  ],
};
