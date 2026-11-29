// Generated from linux-command reference docs; Linux-only.
export default {
  name: "slabtop",
  description: "Display kernel slab cache information in real time",
  options: [
    { name: ["-d","--delay"], description: "Update the displayed information every n seconds; the default is every 3 seconds", args: { name: "n" } },
    { name: ["-s","--sort"], description: "Sort by the specified criterion (see the criteria below or the man page)", args: { name: "S" } },
    { name: ["-o","--once"], description: "Display once and exit" },
    { name: ["-V","--version"], description: "Display the version" },
    { name: "--help", description: "Display help information" },
  ],
};
