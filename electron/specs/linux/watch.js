// Generated from linux-command reference docs; Linux-only.
export default {
  name: "watch",
  description: "Display command output on standard output, often used for periodic or scheduled command execution",
  options: [
    { name: ["-n","--interval"], description: "Set the interval between runs; watch defaults to every 2 seconds, and `-n` or `--interval` changes it", args: { name: "seconds" } },
    { name: ["-d","--differences"], description: "Highlight changed regions; `-d=cumulative` highlights every region that has ever changed, even if the latest run did not change it" },
    { name: ["-t","--no-title"], description: "Turn off the header at the top that shows the interval, command, and current time" },
    { name: ["-h","--help"], description: "Show the help documentation" },
  ],
};
