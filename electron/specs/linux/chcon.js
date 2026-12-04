// Generated from linux-command reference docs; Linux-only.
export default {
  name: "chcon",
  description: "Modify the security context of objects (files)",
  options: [
    { name: ["-h","--no-dereference"], description: "Affect symbolic links instead of the files they reference" },
    { name: "--reference", description: "Use the security context of the specified reference file instead of explicit values", args: { name: "参考文件" } },
    { name: ["-R","--recursive"], description: "Recursively process all files and subdirectories" },
    { name: ["-v","--verbose"], description: "Display diagnostic information for every file processed" },
    { name: ["-u","--user"], description: "Set the target security context user", args: { name: "用户" } },
    { name: ["-r","--role"], description: "Set the target security context role", args: { name: "角色" } },
    { name: ["-t","--type"], description: "Set the target security context type", args: { name: "类型" } },
    { name: ["-l","--range"], description: "Set the target security context range", args: { name: "范围" } },
    { name: "-H", description: "If a command-line argument is a symbolic link to a directory, traverse the link" },
    { name: "-L", description: "Traverse every symbolic link to a directory encountered" },
    { name: "-P", description: "Do not traverse any symbolic links (default)" },
    { name: "--help", description: "Display this help information and exit" },
    { name: "--version", description: "Display version information and exit" },
  ],
};
