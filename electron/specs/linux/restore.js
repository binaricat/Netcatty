// Generated from linux-command reference docs; Linux-only.
export default {
  name: "restore",
  description: "The inverse of the dump command; restores backup files created by dump",
  options: [
    { name: "-b", description: "Set the block size in bytes", args: { name: "区块大小" } },
    { name: "-c", description: "Do not check the dump backup format; only read old-format backup files" },
    { name: "-C", description: "Use compare mode to compare the backed-up files with the current files" },
    { name: "-D", description: "Allow the user to specify the name of the file system", args: { name: "文件系统" } },
    { name: "-f", description: "Read backup data from the specified file and restore it", args: { name: "备份文件" } },
    { name: "-h", description: "Unlink only the directory, not all files related to that directory" },
    { name: "-i", description: "Use interactive mode; restore asks the user questions in sequence during restoration" },
    { name: "-m", description: "Restore files or directories matching the given inode number instead of by file name" },
    { name: "-r", description: "Perform the restore operation" },
    { name: "-R", description: "When fully restoring a file system, check where the restoration should begin" },
    { name: "-s", description: "Specify the backup file number when the backup data spans more than one tape", args: { name: "文件编号" } },
    { name: "-t", description: "List file names if the named files exist in the backup file" },
    { name: "-v", description: "Show the command execution process" },
    { name: "-x", description: "Read the named files from the specified storage media and restore them to the file system if present in the backup" },
    { name: "-y", description: "Do not ask any questions; answer yes to everything and continue executing" },
  ],
};
