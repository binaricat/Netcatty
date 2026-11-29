// Generated from linux-command reference docs; Linux-only.
export default {
  name: "dpkg-preconfigure",
  description: "Ask questions before installing packages on Debian Linux",
  options: [
    { name: "-f", description: "Select the frontend to use", args: { name: "frontend" } },
    { name: "-p", description: "Lowest priority level of questions of interest", args: { name: "priority" } },
    { name: "--apt", description: "Run in apt mode" },
  ],
};
