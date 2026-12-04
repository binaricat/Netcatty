// Generated from linux-command reference docs; Linux-only.
export default {
  name: "cdrecord",
  description: "Optical disc burning command on Linux systems",
  options: [
    { name: "-v", description: "Show detailed progress while burning the disc" },
    { name: "-eject", description: "Eject the disc after burning is complete" },
    { name: "-speed", description: "Set the disc burning speed", args: { name: "刻录倍速" } },
    { name: "--dev", description: "Specify the device number of the recorder found by the `-scanbus` scan", args: { name: "刻录机设备号" } },
    { name: "-scanbus", description: "Scan the system for available disc recorders" },
  ],
};
