// GNU coreutils mv. macOS has a separate BSD spec.
export default {
  name: "mv",
  description: "Move or rename files and directories",
  args: [
    { name: "source", template: ["filepaths", "folders"], isVariadic: true },
    { name: "target", template: ["filepaths", "folders"] },
  ],
  options: [
    { name: ["-b", "--backup"], description: "Make a backup of each existing destination file" },
    { name: ["-f", "--force"], description: "Do not prompt before overwriting" },
    { name: ["-i", "--interactive"], description: "Prompt before overwrite" },
    { name: ["-n", "--no-clobber"], description: "Do not overwrite an existing file" },
    { name: ["-S", "--suffix"], description: "Override the usual backup suffix", args: { name: "suffix" } },
    { name: ["-t", "--target-directory"], description: "Move all source arguments into the target directory", args: { name: "directory", template: ["folders"] } },
    { name: ["-T", "--no-target-directory"], description: "Treat the destination as a normal file, not a directory" },
    { name: ["-u", "--update"], description: "Move only when the source is newer than the destination" },
    { name: ["-v", "--verbose"], description: "Cause mv to be verbose, showing files as they are moved" },
    { name: ["-Z", "--context"], description: "Set the SELinux security context of the destination" },
    { name: "--strip-trailing-slashes", description: "Remove trailing slashes from source arguments" },
    { name: "--help", description: "Display help text" },
    { name: "--version", description: "Display version information" },
  ],
};
