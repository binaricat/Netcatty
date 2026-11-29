// Generated from linux-command reference docs; Linux-only.
export default {
  name: "diffstat",
  description: "Display a histogram of the diff command's output",
  options: [
    { name: "-n", description: "Specify the file name length; it must be greater than or equal to the longest file name", args: { name: "文件名长度" } },
    { name: "-p", description: "Same as -n, but the file name length here includes the file path", args: { name: "文件名长度" } },
    { name: "-w", description: "Specify the width of the output columns" },
    { name: "-v", description: "Display version information" },
  ],
};
