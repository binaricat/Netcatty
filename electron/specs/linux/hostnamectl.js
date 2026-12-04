// Generated from linux-command reference docs; Linux-only.
export default {
  name: "hostnamectl",
  description: "Query or change the system hostname and related settings",
  options: [
    { name: ["-h","--help"], description: "Show this help." },
    { name: "--version", description: "Show the package version." },
    { name: "--no-ask-password", description: "Do not prompt for a password." },
    { name: ["-H","--host"], description: "Operate on the remote host.", args: { name: "USER@HOST" } },
    { name: ["-M","--machine"], description: "Operate on a local container; specify the name of the container to connect to.", args: { name: "CONTAINER" } },
    { name: ["--transient","--static","--pretty"], description: "If status (or no explicit command) is invoked with one of these switches, hostnamectl prints only that selected hostname." },
  ],
};
