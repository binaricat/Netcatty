// Generated from linux-command reference docs; Linux-only.
export default {
  name: "chgrp",
  description: "Change the group ownership of files or directories",
  options: [
    { name: ["-R","--recursive"], description: "Recursively process all files and subdirectories under the given directory" },
    { name: ["-c","--changes"], description: "Like -v, but report only the changed parts" },
    { name: ["-f","--quiet","--silent"], description: "Suppress error messages" },
    { name: ["-h","--no-dereference"], description: "Modify symbolic links themselves rather than any files they point to" },
    { name: "-H", description: "If a command-line argument is a symbolic link to a directory, traverse it" },
    { name: "-L", description: "Traverse every symbolic link to a directory encountered" },
    { name: "-P", description: "Do not traverse any symbolic links (default)" },
    { name: ["-v","--verbose"], description: "Display the command execution process" },
    { name: "--reference", description: "Set the group of each file to that of the reference file or directory", args: { name: "参考文件或目录" } },
  ],
};
