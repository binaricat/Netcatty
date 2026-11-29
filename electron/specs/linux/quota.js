// Generated from linux-command reference docs; Linux-only.
export default {
  name: "quota",
  description: "Display used disk space and quota limits",
  options: [
    { name: "-g", description: "List disk space limits for groups" },
    { name: "-q", description: "Concise list, showing only entries that exceed their limits" },
    { name: "-u", description: "List disk space limits for users" },
    { name: "-v", description: "Show the space limits of the user or group on all storage devices mounted on the system" },
    { name: "-V", description: "Display version information" },
  ],
};
