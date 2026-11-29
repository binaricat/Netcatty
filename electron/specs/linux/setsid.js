// Generated from linux-command reference docs; Linux-only.
export default {
  name: "setsid",
  description: "Run a program in a new session",
  options: [
    { name: ["-c","--ctty"], description: "Set the controlling terminal to the current controlling terminal" },
    { name: ["-f","--fork"], description: "Always fork" },
    { name: ["-w","--wait"], description: "Wait for the program to exit and use the same exit status" },
  ],
};
