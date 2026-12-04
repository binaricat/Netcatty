// Generated from linux-command reference docs; Linux-only.
export default {
  name: "free",
  description: "Display memory usage",
  options: [
    { name: "-b", description: "Display memory usage in bytes" },
    { name: "-k", description: "Display memory usage in kilobytes" },
    { name: "-m", description: "Display memory usage in megabytes" },
    { name: "-g", description: "Display memory usage in gigabytes" },
    { name: "-o", description: "Do not display the buffer adjustment column" },
    { name: "-s", description: "Continuously observe memory usage", args: { name: "间隔秒数" } },
    { name: "-t", description: "Display the total memory column" },
    { name: "-V", description: "Display version information" },
    { name: ["-h","--human"], description: "Automatically scale to the shortest three-digit unit and print the output" },
  ],
};
