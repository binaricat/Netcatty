// Generated from linux-command reference docs; Linux-only.
export default {
  name: "compress",
  description: "Compress data files using Lempress-Ziv encoding",
  options: [
    { name: "-f", description: "Force overwrite of target files without prompting the user" },
    { name: "-c", description: "Write results to standard output; no files are changed" },
    { name: "-r", description: "Operate recursively" },
    { name: "-b", description: "Specify compression efficiency as a value from 9 to 16, default 16; higher values give better compression", args: { name: "压缩效率" } },
    { name: "-d", description: "Decompress files instead of compressing them" },
    { name: "-v", description: "Display the command execution process" },
    { name: "-V", description: "Display the command version and program default values" },
  ],
};
