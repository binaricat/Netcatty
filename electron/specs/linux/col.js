// Generated from linux-command reference docs; Linux-only.
export default {
  name: "col",
  description: "Filter control characters",
  options: [
    { name: "-b", description: "Filter out all control characters, including RLF and HRLF" },
    { name: "-f", description: "Filter out RLF characters but allow HRLF characters to appear" },
    { name: "-x", description: "Represent tab characters with multiple space characters" },
    { name: "-l", description: "Specify the memory buffer size; the default buffer is 128 columns, and users can set their own", args: { name: "缓冲区列数" } },
  ],
};
