// Generated from linux-command reference docs; Linux-only.
export default {
  name: "mtools",
  description: "Display the commands supported by mtools",
  options: [
    { name: "-a", description: "Automatically change the target's long file name when a long name conflict occurs" },
    { name: "-A", description: "Automatically change the target's short name when a short name conflicts but the long names differ" },
    { name: "-o", description: "Overwrite the existing file with the target file when a long name conflict occurs" },
    { name: "-O", description: "Overwrite the existing file when a short name conflicts but the long names differ" },
    { name: "-r", description: "Ask the user to change the target's long file name when a long name conflict occurs" },
    { name: "-R", description: "Ask the user to change the target's short name when a short name conflicts but the long names differ" },
    { name: "-s", description: "Skip the target file when a long name conflict occurs" },
    { name: "-S", description: "Skip the target file when a short name conflicts but the long names differ" },
    { name: "-v", description: "Show detailed descriptions during execution" },
    { name: "-V", description: "Show version information" },
  ],
};
