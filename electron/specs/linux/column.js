// Generated from linux-command reference docs; Linux-only.
export default {
  name: "column",
  description: "Format file output into columns",
  options: [
    { name: ["-c","--columns"], description: "Output width (in characters)", args: { name: "width" } },
    { name: ["-t","--table"], description: "Create a table (characters in each column are aligned)" },
    { name: ["-s","--separator"], description: "Specify the delimiter used to recognize table columns", args: { name: "string" } },
    { name: ["-o","--output-separator"], description: "Column separator for output tables, defaults to two spaces", args: { name: "string" } },
    { name: ["-x","--fillrows"], description: "Fill rows before columns" },
    { name: ["-N","--table-columns"], description: "Add column names (comma-separated)", args: { name: "names" } },
    { name: ["-J","--json"], description: "Format output as JSON (requires -N/--table-columns)" },
    { name: ["-h","--help"], description: "Display this help" },
    { name: ["-V","--version"], description: "Output version information" },
  ],
};
