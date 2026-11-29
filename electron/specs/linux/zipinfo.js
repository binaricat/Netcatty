// Generated from linux-command reference docs; Linux-only.
export default {
  name: "zipinfo",
  description: "List information about compressed zip files",
  options: [
    { name: "-1", description: "List only the file names" },
    { name: "-2", description: "Similar in effect to specifying -1, but can be combined with -h, -t and -z" },
    { name: "-h", description: "List only the archive's own file name (the header line), not the individual files" },
    { name: "-l", description: "Similar in effect to specifying -m, but lists original file sizes instead of each file's compression ratio" },
    { name: "-m", description: "Similar in effect to specifying -s, but also lists each file's compression ratio" },
    { name: "-M", description: "When the information exceeds one screen, page it in a manner similar to the more command" },
    { name: "-s", description: "List the contents of the archive in a style similar to running the ls -l command" },
    { name: "-t", description: "List only the number of files in the archive, the file sizes before and after compression, and the compression ratio" },
    { name: "-T", description: "List each file's date and time in the order of year, month, day, hour, minute and second" },
    { name: "-v", description: "Show detailed information for each file in the archive" },
    { name: "-x", description: "Do not list information for files matching the pattern", args: { name: "范本样式" } },
    { name: "-z", description: "Display the archive comment if the archive contains one" },
  ],
};
