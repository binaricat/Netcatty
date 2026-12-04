// Generated from linux-command reference docs; Linux-only.
export default {
  name: "convertquota",
  description: "Convert old quota files to the new format",
  options: [
    { name: "-u", description: "Only convert the user disk quota data file" },
    { name: "-g", description: "Only convert the group disk quota data file" },
    { name: "-f", description: "Convert old disk quota data files to the new format" },
    { name: "-e", description: "Convert the new file format from big-endian to little-endian" },
  ],
};
