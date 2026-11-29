// Generated from linux-command reference docs; Linux-only.
export default {
  name: "logger",
  description: "Record entries in the system log",
  options: [
    { name: ["-T","--tcp"], description: "Use a stream connection (TCP)" },
    { name: ["-d","--udp"], description: "Use datagrams (UDP)" },
    { name: ["-i","--id"], description: "Log the process ID of each logger invocation on every line" },
    { name: ["-f","--file"], description: "Log the contents of the specified file", args: { name: "file" } },
    { name: ["-h","--help"], description: "Show help text and exit" },
    { name: ["-n","--server"], description: "Write to the specified remote syslog server over UDP instead of the built-in syslog routine", args: { name: "name" } },
    { name: ["-P","--port"], description: "Use the specified UDP port; the default port is 514", args: { name: "port" } },
    { name: ["-p","--priority"], description: "Specify the priority of the input message as a number or in facility.level form (e.g. local3.info); default is user.notice", args: { name: "prio" } },
    { name: ["-s","--stderr"], description: "Output standard error to the system log" },
    { name: ["-t","--tag"], description: "Specify the tag recorded with each message", args: { name: "tag" } },
    { name: ["-u","--socket"], description: "Write to the specified socket instead of the built-in syslog routine", args: { name: "socket" } },
    { name: ["-V","--version"], description: "Output version information and exit" },
  ],
};
