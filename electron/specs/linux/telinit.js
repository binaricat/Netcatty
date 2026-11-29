// Generated from linux-command reference docs; Linux-only.
export default {
  name: "telinit",
  description: "Switch the runlevel of the currently running system",
  options: [
    { name: "-t", description: "Specify the number of seconds to wait.", args: { name: "秒数" } },
    { name: "-e", description: "Specify extra environment variables to include in the event along with RUNLEVEL and PREVLEVEL.", args: { name: "键=值" } },
  ],
};
