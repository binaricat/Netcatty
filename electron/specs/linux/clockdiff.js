// Generated from linux-command reference docs; Linux-only.
export default {
  name: "clockdiff",
  description: "Measure the time difference between two Linux hosts",
  options: [
    { name: "-o", description: "Use the IP timestamp option to measure the time difference with only 3 timestamps" },
    { name: "-o1", description: "Use the IP timestamp option with 4 timestamps; if neither -o nor -o1 is set, use ICMP timestamps" },
  ],
};
