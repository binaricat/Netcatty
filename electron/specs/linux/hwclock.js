// Generated from linux-command reference docs; Linux-only.
export default {
  name: "hwclock",
  description: "Display and set the hardware clock",
  options: [
    { name: "--adjust", description: "Every hardware clock change is logged in `/etc/adjtime`; use this to estimate the drift from those records and correct the clock." },
    { name: "--debug", description: "Display detailed information while hwclock runs." },
    { name: "--directisa", description: "hwclock normally accesses the hardware clock via `/dev/rtc`; use this to access it directly with I/O instructions when that fails." },
    { name: "--hctosys", description: "Set the system clock to match the current hardware clock." },
    { name: ["--set","--date"], description: "Set the hardware clock, with the date and time given by `--date`.", args: { name: "日期与时间" } },
    { name: "--show", description: "Display the hardware clock's time and date." },
    { name: "--systohc", description: "Set the hardware clock to match the current system clock." },
    { name: "--test", description: "Only test the program; do not actually change the hardware clock." },
    { name: "--utc", description: "Use Coordinated Universal Time (UTC); hwclock performs the conversion." },
    { name: "--version", description: "Display version information." },
  ],
};
