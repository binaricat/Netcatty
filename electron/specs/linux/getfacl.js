// Generated from linux-command reference docs; Linux-only.
export default {
  name: "getfacl",
  description: "Display the access control lists (ACLs) of files",
  options: [
    { name: ["-a","--access"], description: "Display the file access control list." },
    { name: ["-d","--default"], description: "Display the default access control list." },
    { name: ["-c","--omit-header"], description: "Omit the comment header (the first three lines of each file's output)." },
    { name: ["-e","--all-effective"], description: "Print all effective-rights comments, even when identical to the permissions defined by the ACL entry." },
    { name: ["-E","--no-effective"], description: "Do not print effective-rights comments." },
    { name: ["-s","--skip-base"], description: "Skip files that only have the base ACL entries (owner, group, other)." },
    { name: ["-R","--recursive"], description: "Recursively list the ACLs of all files and directories." },
    { name: ["-L","--logical"], description: "Logical path: follow symlinks to directories; symlink arguments are followed but subdirectory symlinks are skipped by default. Only with -R." },
    { name: ["-P","--physical"], description: "Physical path: do not follow symlinks to directories and skip symlink arguments too. Only effective with -R." },
    { name: ["-t","--tabular"], description: "Tabular output showing ACL and default ACL; masked permissions and the ACL_USER_OBJ/ACL_GROUP_OBJ tags appear in uppercase." },
    { name: ["-p","--absolute-names"], description: "Do not strip leading slash characters, which are stripped by default." },
    { name: ["-n","--numeric"], description: "List numeric user and group IDs." },
    { name: ["-v","--version"], description: "Print the getfacl version and exit." },
    { name: ["-h","--help"], description: "Print help for the command-line options." },
  ],
};
