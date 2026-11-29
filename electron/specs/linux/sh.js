// Generated from linux-command reference docs; Linux-only.
export default {
  name: "sh",
  description: "Shell command interpreter",
  options: [
    { name: "-c", description: "Read commands from the string following -c", args: { name: "string" } },
    { name: "-i", description: "Enable interactive mode for scripts" },
    { name: "-n", description: "Perform a syntax check on the shell script" },
    { name: "-x", description: "Trace each statement of the shell script as it executes" },
  ],
};
