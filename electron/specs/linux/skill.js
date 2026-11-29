// Generated from linux-command reference docs; Linux-only.
export default {
  name: "skill",
  description: "Send signals to selected processes to freeze them",
  options: [
    { name: "-f", description: "Fast mode" },
    { name: "-i", description: "Interactive mode; confirm each step" },
    { name: "-v", description: "Verbose mode" },
    { name: "-w", description: "Activation mode" },
    { name: "-V", description: "Display the version number" },
    { name: "-t", description: "Specify the terminal number of the process" },
    { name: "-u", description: "Specify the user who started the process" },
    { name: "-p", description: "Specify the process ID" },
    { name: "-c", description: "Specify the name of the command that started the process" },
  ],
};
