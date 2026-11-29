// Generated from linux-command reference docs; Linux-only.
export default {
  name: "jobs",
  description: "Display the status of jobs",
  options: [
    { name: "-l", description: "Additionally list the PID in job information" },
    { name: "-n", description: "List only jobs whose status has changed since the last notification" },
    { name: "-p", description: "List only PIDs" },
    { name: "-r", description: "Output only running jobs" },
    { name: "-s", description: "Output only stopped jobs" },
  ],
};
