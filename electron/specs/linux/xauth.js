// Generated from linux-command reference docs; Linux-only.
export default {
  name: "xauth",
  description: "Display and edit the authorization information used to connect to the X server",
  options: [
    { name: "-f", description: "Use the specified authorization file instead of the default one", args: { name: "file" } },
    { name: "-q", description: "Quiet mode; do not print unsolicited status information" },
    { name: "-v", description: "Verbose mode; print details about the specified operations" },
    { name: "-i", description: "Ignore authorization file locks" },
    { name: "-b", description: "Perform any operation and break the authorization file lock" },
  ],
};
