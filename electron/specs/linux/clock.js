// Generated from linux-command reference docs; Linux-only.
export default {
  name: "clock",
  description: "Adjust the RTC time",
  options: [
    { name: "--adjust", description: "Use the average difference recorded in /etc/adjtime by --set or --systohc to adjust the hardware clock automatically" },
    { name: "--debug", description: "Show the detailed execution process to help troubleshoot or understand the program" },
    { name: "--directisa", description: "Access the hardware clock directly without the /dev/rtc device, for old ISA-bus machines" },
    { name: "--getepoch", description: "Print the kernel's hardware clock epoch value to standard output" },
    { name: "--hctosys", description: "Set the system time to match the hardware clock" },
    { name: "--set", description: "Set the hardware clock date and time" },
    { name: "--date", description: "Specify the date and time for the hardware clock", args: { name: "日期时间" } },
    { name: "--setepoch", description: "Set the kernel hardware clock epoch value" },
    { name: "--epoch", description: "Set the kernel hardware clock epoch value; the year is given as four digits", args: { name: "年份" } },
    { name: "--show", description: "Read the hardware clock time and print it to standard output" },
    { name: "--systohc", description: "Store the system time into the hardware clock" },
    { name: "--test", description: "Only test; do not actually write to the hardware clock or system time" },
    { name: "--utc", description: "Treat the hardware clock time as UTC (also called CUT or UCT)" },
    { name: "--version", description: "Display version information" },
  ],
};
