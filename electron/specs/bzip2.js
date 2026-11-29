// bzip2 block-sorting compressor (1.0.8 options, checked against --help).
export default {
  name: "bzip2",
  description: "Block-sorting file compressor",
  args: { name: "file", template: ["filepaths"], isVariadic: true },
  options: [
    { name: ["-h", "--help"], description: "Display help text" },
    { name: ["-d", "--decompress"], description: "Force decompression" },
    { name: ["-z", "--compress"], description: "Force compression" },
    { name: ["-k", "--keep"], description: "Keep input files" },
    { name: ["-f", "--force"], description: "Overwrite existing output files" },
    { name: ["-t", "--test"], description: "Test compressed file integrity" },
    { name: ["-c", "--stdout"], description: "Write to standard output" },
    { name: ["-q", "--quiet"], description: "Suppress noncritical error messages" },
    { name: ["-v", "--verbose"], description: "Be verbose" },
    { name: ["-L", "--license"], description: "Display software version and license" },
    { name: ["-V", "--version"], description: "Display version information" },
    { name: ["-s", "--small"], description: "Use less memory" },
    { name: "-1", description: "Set block size to 100k" },
    { name: "-9", description: "Set block size to 900k" },
    { name: "--fast", description: "Alias for -1" },
    { name: "--best", description: "Alias for -9" },
  ],
};
