// Generated from linux-command reference docs; Linux-only.
export default {
  name: "disown",
  description: "Remove jobs from the current shell",
  options: [
    { name: "-h", description: "Mark each job so it does not receive SIGHUP when the shell receives SIGHUP" },
    { name: "-a", description: "Remove all jobs" },
    { name: "-r", description: "Remove running jobs" },
  ],
};
