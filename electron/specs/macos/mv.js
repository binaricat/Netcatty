// macOS BSD mv. GNU options live in the root spec.
export default {
  name: "mv",
  description: "Move or rename files and directories",
  args: [
    { name: "source", template: ["filepaths", "folders"], isVariadic: true },
    { name: "target", template: ["filepaths", "folders"] },
  ],
  options: [
    { name: "-f", description: "Do not prompt before overwriting the destination" },
    { name: "-h", description: "If the destination is a symbolic link to a directory, do not follow it" },
    { name: "-i", description: "Prompt before overwriting an existing file" },
    { name: "-n", description: "Do not overwrite an existing file" },
    { name: "-v", description: "Cause mv to be verbose, showing files as they are moved" },
  ],
};
