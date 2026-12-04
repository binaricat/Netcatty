// Generated from linux-command reference docs; Linux-only.
export default {
  name: "znew",
  description: "Convert .Z archives into .gz archives compressed by the gzip command",
  options: [
    { name: "-f", description: "Force the conversion even if the target .gz file already exists" },
    { name: "-t", description: "Test the new file before deleting the original file" },
    { name: "-v", description: "Show the file names and the compression ratio of each file" },
    { name: "-9", description: "Use the highest compression ratio, which is slower" },
    { name: "-P", description: "Perform the conversion using a pipe to reduce disk space usage" },
    { name: "-K", description: "Keep the .Z file when it is smaller than the .gz file" },
  ],
};
