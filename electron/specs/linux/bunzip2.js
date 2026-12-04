// Generated from linux-command reference docs; Linux-only.
export default {
  name: "bunzip2",
  description: "Decompress files in .bz2 format.",
  options: [
    { name: ["-f","--force"], description: "When decompressing, if the output file has the same name as an existing file, it is not overwritten by default." },
    { name: ["-k","--keep"], description: "After decompressing, the original compressed file is deleted by default; use this option to keep the compressed file." },
    { name: ["-s","--small"], description: "Reduce memory usage during program execution." },
    { name: ["-v","--verbose"], description: "Display detailed information while decompressing files." },
    { name: ["-L","--license"], description: "Display version information." },
    { name: ["-V","--version"], description: "Display version information." },
  ],
};
