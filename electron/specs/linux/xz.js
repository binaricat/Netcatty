// Generated from linux-command reference docs; Linux-only.
export default {
  name: "xz",
  description: "A high-compression-ratio tool for POSIX platforms",
  options: [
    { name: ["-z","--compress"], description: "Force compression" },
    { name: ["-d","--decompress","--uncompress"], description: "Force decompression" },
    { name: ["-t","--test"], description: "Test the integrity of compressed files" },
    { name: ["-l","--list"], description: "List information about .xz files" },
    { name: ["-k","--keep"], description: "Keep (do not delete) the input files" },
    { name: ["-f","--force"], description: "Force overwriting of output files and (de)compression links" },
    { name: ["-c","--stdout","--to-stdout"], description: "Write to standard output and do not delete the input files" },
    { name: ["-0","-9"], description: "Compression preset level, default 6; consider decompression memory usage before using 7-9" },
    { name: ["-e","--extreme"], description: "Try to improve the compression ratio by using more CPU time; does not affect decompression memory" },
    { name: ["-T","--threads"], description: "Use at most NUM threads, default 1; set to 0 to use as many threads as processor cores", args: { name: "NUM" } },
    { name: ["-q","--quiet"], description: "Suppress warnings; specify twice to suppress errors" },
    { name: ["-v","--verbose"], description: "Be verbose; specify twice for even more detailed information" },
    { name: ["-h","--help"], description: "Display this short help and exit" },
    { name: ["-H","--long-help"], description: "Display more help (also lists advanced options)" },
    { name: ["-V","--version"], description: "Display the version number and exit" },
  ],
};
