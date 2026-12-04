// Generated from linux-command reference docs; Linux-only.
export default {
  name: "zcat",
  description: "Display the contents of files in a compressed archive",
  options: [
    { name: "-S", description: "Specify the suffix of a gzip-format archive; use this when the suffix is not a standard archive suffix" },
    { name: "-c", description: "Write the file contents to standard output" },
    { name: "-d", description: "Perform decompression" },
    { name: "-l", description: "List the files contained in the archive" },
    { name: "-L", description: "Display software license information" },
    { name: "-q", description: "Suppress warning messages" },
    { name: "-r", description: "Recurse into directories" },
    { name: "-t", description: "Test the integrity of the compressed file" },
    { name: "-V", description: "Display version information for the command" },
    { name: "-9", description: "Use a higher compression ratio" },
  ],
};
