// Generated from linux-command reference docs; Linux-only.
export default {
  name: "mapfile",
  description: "Read lines from standard input and assign them to an array",
  options: [
    { name: "-d", description: "Set delim as the line delimiter instead of the default newline", args: { name: "delim" } },
    { name: "-n", description: "Read at most count lines from standard input; if count is zero, read all lines", args: { name: "count" } },
    { name: "-O", description: "Start assigning at array index origin; the default index is 0", args: { name: "origin" } },
    { name: "-s", description: "Skip reading the first count lines", args: { name: "count" } },
    { name: "-t", description: "Remove the line delimiter delim (default: newline) when reading" },
    { name: "-u", description: "Read from file descriptor fd", args: { name: "fd" } },
    { name: "-C", description: "Call the callback statement every time quantum lines have been read", args: { name: "callback" } },
    { name: "-c", description: "Set the number of lines read to quantum", args: { name: "quantum" } },
  ],
};
