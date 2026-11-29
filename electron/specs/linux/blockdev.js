// Generated from linux-command reference docs; Linux-only.
export default {
  name: "blockdev",
  description: "Call block device control programs from the command line.",
  options: [
    { name: "-V", description: "Print the version number and exit" },
    { name: "-q", description: "Quiet mode" },
    { name: "-v", description: "Verbose mode" },
    { name: "--setro", description: "Set the device to read-only" },
    { name: "--setrw", description: "Set the device to read-write" },
    { name: "--getro", description: "Print the read-only status: \"1\" means read-only, \"0\" means not read-only" },
    { name: "--getss", description: "Print the sector size, usually 521" },
    { name: "--flushbufs", description: "Flush buffers" },
    { name: "--rereadpt", description: "Re-read the partition table" },
  ],
};
