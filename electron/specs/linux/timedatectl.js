// Generated from linux-command reference docs; Linux-only.
export default {
  name: "timedatectl",
  description: "Set or query system time, date, time zone and related configuration in Linux",
  options: [
    { name: ["-h","--help"], description: "Show help information." },
    { name: "--version", description: "Show the package version." },
    { name: "--no-pager", description: "Do not pipe output into a pager." },
    { name: "--no-ask-password", description: "Do not prompt for a password." },
    { name: ["-H","--host"], description: "Operate on a remote host.", args: { name: "USER@HOST" } },
    { name: ["-M","--machine"], description: "Operate on a local container.", args: { name: "CONTAINER" } },
    { name: "--adjust-system-clock", description: "Adjust the system clock when changing the local RTC mode." },
    { name: "--monitor", description: "Monitor the status of systemd-timesyncd." },
    { name: ["-p","--property"], description: "Show only the property with this name.", args: { name: "NAME" } },
    { name: ["-a","--all"], description: "Show all properties, including empty ones." },
    { name: "--value", description: "When showing properties, print only the values." },
  ],
};
