// GNU coreutils rm. macOS has a separate BSD spec.
export default {
  name: "rm",
  description: "Remove files and directories",
  args: { name: "file", template: ["filepaths", "folders"], isVariadic: true },
  options: [
    { name: ["-d", "--dir"], description: "Remove empty directories" },
    { name: ["-f", "--force"], description: "Ignore nonexistent files and missing operands, and never prompt" },
    { name: "-i", description: "Prompt before every removal" },
    { name: "-I", description: "Prompt once before removing more than three files or removing recursively" },
    { name: "--interactive", description: "Prompt according to WHEN: never, once, or always" },
    { name: "--one-file-system", description: "Do not remove a file on a different file system" },
    { name: "--no-preserve-root", description: "Do not treat / specially" },
    { name: "--preserve-root", description: "Do not remove /" },
    { name: ["-r", "-R", "--recursive"], description: "Remove directories and their contents recursively" },
    { name: ["-v", "--verbose"], description: "Explain what is being done" },
    { name: "--help", description: "Display help text" },
    { name: "--version", description: "Display version information" },
  ],
};
