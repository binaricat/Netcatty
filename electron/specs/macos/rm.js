// macOS BSD rm. GNU options live in the root spec.
export default {
  name: "rm",
  description: "Remove files and directories",
  args: { name: "file", template: ["filepaths", "folders"], isVariadic: true },
  options: [
    { name: "-d", description: "Remove empty directories" },
    { name: "-f", description: "Attempt to remove files without prompting for confirmation" },
    { name: "-i", description: "Request confirmation before removing each file" },
    { name: "-I", description: "Request confirmation once if more than three files are being removed or recursively" },
    { name: "-P", description: "No effect; kept only for backwards compatibility" },
    { name: ["-r", "-R"], description: "Remove the file hierarchy rooted at each file argument" },
    { name: "-v", description: "Be verbose when deleting files" },
    { name: "-W", description: "Attempt to undelete the named files" },
    { name: "-x", description: "Do not cross mount points when removing a hierarchy" },
  ],
};
