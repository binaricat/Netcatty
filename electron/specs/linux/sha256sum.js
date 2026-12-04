// Generated from linux-command reference docs; Linux-only.
export default {
  name: "sha256sum",
  description: "Compute the SHA-256 hash values of files",
  options: [
    { name: ["-b","--binary"], description: "Read in binary mode" },
    { name: ["-c","--check"], description: "Read SHA256 checksums from files and check them" },
    { name: "--tag", description: "Create a BSD-style checksum" },
    { name: ["-t","--text"], description: "Read in text mode (default)" },
    { name: ["-z","--zero"], description: "End each output line with NUL instead of newline, and disable filename escaping" },
    { name: "--help", description: "Display this help and exit" },
    { name: "--version", description: "Output version information and exit" },
  ],
};
