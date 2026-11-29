// Generated from linux-command reference docs; Linux-only.
export default {
  name: "pvck",
  description: "Check the consistency of LVM metadata on physical volumes",
  options: [
    { name: "-d", description: "Debug mode" },
    { name: "-v", description: "Verbose mode" },
    { name: "--labelsector", description: "Specify the sector where the LVE label is located", args: { name: "sector" } },
  ],
};
