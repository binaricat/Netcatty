// Generated from linux-command reference docs; Linux-only.
export default {
  name: "strings",
  description: "Find printable strings in object files or binary files",
  options: [
    { name: ["-a","--all"], description: "Scan the whole file instead of only the initialized and loaded sections of the object file" },
    { name: ["-f","--print-file-name"], description: "Print the file name before each string" },
    { name: ["-n","--bytes"], description: "Find and print all NUL-terminated string sequences of at least number characters", args: { name: "number" } },
    { name: ["-t","--radix"], description: "Print the offset of each string in octal, decimal, or hexadecimal", args: { name: "o,d,x" } },
    { name: "-o", description: "Same as --radix=o; print string offsets in octal" },
    { name: ["-T","--target"], description: "Specify the binary file format", args: { name: "format" } },
    { name: ["-e","--encoding"], description: "Select character size and ordering: s = 7-bit, S = 8-bit, b/l = 16-bit, B/L = 32-bit", args: { name: "s,S,b,l,B,L" } },
  ],
};
