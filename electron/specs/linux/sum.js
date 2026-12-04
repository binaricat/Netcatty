// Generated from linux-command reference docs; Linux-only.
export default {
  name: "sum",
  description: "Compute file checksums and display block counts",
  options: [
    { name: "-r", description: "Use the BSD checksum algorithm with 1K blocks" },
    { name: "-s", description: "Use the System V checksum algorithm with 512-byte blocks" },
  ],
};
