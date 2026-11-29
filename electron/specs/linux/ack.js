// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ack",
  description: "A text search tool that is more convenient than grep",
  options: [
    { name: "-c", description: "Count the number of matches" },
    { name: "-i", description: "Ignore case" },
    { name: "-h", description: "Do not show file names" },
    { name: "-l", description: "Show only file names" },
    { name: "-n", description: "Show line numbers" },
    { name: "-v", description: "Show non-matching lines" },
    { name: "-L", description: "Show names of files that do not contain a match" },
    { name: "-f", description: "Find files whose names exactly match" },
    { name: "-g", description: "Find files whose names match the given regular expression" },
    { name: "-G", description: "Search only files whose names match the regular expression" },
    { name: "--line", description: "Output only the given line of every file, e.g. --line=1 outputs the second line", args: { name: "N" } },
    { name: "--pager", description: "Display results through the given pager, e.g. --pager='less -R'", args: { name: "command" } },
    { name: "--noheading", description: "Do not print file name headings in the output" },
    { name: "--nocolor", description: "Do not colorize matching text" },
    { name: "--sort-files", description: "Sort the files found" },
    { name: "--python", description: "Search only Python files" },
  ],
};
