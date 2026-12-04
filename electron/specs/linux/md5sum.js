// Generated from linux-command reference docs; Linux-only.
export default {
  name: "md5sum",
  description: "Tool for computing and verifying file message digests",
  options: [
    { name: "-b", description: "Read files in binary mode" },
    { name: ["-t","--text"], description: "Treat input files as text files" },
    { name: "-c", description: "Read MD5 checksums from the specified file and verify them" },
    { name: "--status", description: "Output nothing when verification succeeds" },
    { name: "-w", description: "Warn when the checksum verification is incorrect" },
  ],
};
