// Generated from linux-command reference docs; Linux-only.
export default {
  name: "dmesg",
  description: "Display Linux system boot information",
  options: [
    { name: "-c", description: "Clear the ring buffer contents after displaying the information" },
    { name: "-s", description: "Preset to 8196, exactly the size of the ring buffer", args: { name: "缓冲区大小" } },
    { name: "-n", description: "Set the level of recorded messages", args: { name: "level" } },
  ],
};
