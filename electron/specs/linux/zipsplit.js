// Generated from linux-command reference docs; Linux-only.
export default {
  name: "zipsplit",
  description: "Split a large zip archive into several smaller zip archives",
  options: [
    { name: "-n", description: "Specify the size of each zip file after splitting" },
    { name: "-t", description: "Report the sizes of the smaller zip files that will be produced" },
    { name: "-b", description: "Specify where the split zip files are stored" },
  ],
};
