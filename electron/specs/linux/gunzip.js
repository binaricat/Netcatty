// Generated from linux-command reference docs; Linux-only.
export default {
  name: "gunzip",
  description: "Decompress files",
  options: [
    { name: ["-a","--ascii"], description: "Use ASCII text mode" },
    { name: ["-c","--stdout","--to-stdout"], description: "Write decompressed files to standard output" },
    { name: ["-f","--force"], description: "Force decompression, ignoring whether the file name or hard link exists and whether the file is a symbolic link" },
    { name: ["-h","--help"], description: "Online help" },
    { name: ["-l","--list"], description: "List information about the compressed file" },
    { name: ["-L","--license"], description: "Display version and copyright information" },
    { name: ["-n","--no-name"], description: "When decompressing, ignore the original file name and timestamp contained in the archive" },
    { name: ["-N","--name"], description: "When decompressing, restore the original file name and timestamp contained in the archive to the decompressed file" },
    { name: ["-q","--quiet"], description: "Suppress warning messages" },
    { name: ["-r","--recursive"], description: "Recurse into directories and process all files and subdirectories" },
    { name: ["-S","--suffix"], description: "Change the compression suffix string", args: { name: "压缩字尾字符串" } },
    { name: ["-t","--test"], description: "Test the compressed file for integrity" },
    { name: ["-v","--verbose"], description: "Show the execution process" },
    { name: ["-V","--version"], description: "Display version information" },
  ],
};
