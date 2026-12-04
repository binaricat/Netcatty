// Generated from linux-command reference docs; Linux-only.
export default {
  name: "sftp-server",
  description: "Server-side program for the SFTP protocol",
  options: [
    { name: "-d", description: "Debug mode; output debug information to the system log" },
    { name: "-f", description: "Specify the syslog facility type (e.g. DAEMON, USER)", args: { name: "facility" } },
    { name: "-l", description: "Specify the log level (QUIET, FATAL, ERROR, INFO, VERBOSE, DEBUG, DEBUG1, DEBUG2, DEBUG3)", args: { name: "log_level" } },
    { name: "-P", description: "Write the process PID to the specified file", args: { name: "pid_file" } },
    { name: "-t", description: "SFTP protocol version (2-6)", args: { name: "version" } },
    { name: "-u", description: "Set the umask value for created files", args: { name: "umask" } },
  ],
};
