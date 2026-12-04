// Generated from linux-command reference docs; Linux-only.
export default {
  name: "dpkg-reconfigure",
  description: "Reconfigure an already installed package on Debian Linux",
  options: [
    { name: "-a", description: "Reconfigure all packages" },
    { name: ["-u","--unseen-only"], description: "Only show questions that have not been asked before" },
    { name: "--default-priority", description: "Use the default priority instead of “low”" },
    { name: "--force", description: "Force the operation; use this option with caution" },
    { name: "--no-reload", description: "Do not reload templates lightly (use with caution)" },
    { name: ["-f","--frontend"], description: "Specify the debconf frontend to use", args: { name: "frontend" } },
    { name: ["-p","--priority"], description: "Specify the priority of the questions to display", args: { name: "priority" } },
    { name: "--terse", description: "Enable terse mode" },
  ],
};
