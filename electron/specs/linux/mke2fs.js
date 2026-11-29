// Generated from linux-command reference docs; Linux-only.
export default {
  name: "mke2fs",
  description: "Create an \"etc2/etc3\" file system on a disk partition",
  options: [
    { name: "-b", description: "Specify the block size in bytes", args: { name: "区块大小" } },
    { name: "-c", description: "Check for bad blocks" },
    { name: "-f", description: "Specify the size of non-contiguous fragments in bytes", args: { name: "不连续区段大小" } },
    { name: "-F", description: "Force mke2fs regardless of the specified device" },
    { name: "-i", description: "Specify the bytes-per-inode ratio", args: { name: "字节" } },
    { name: "-N", description: "Specify the number of inodes to create", args: { name: "inode数" } },
    { name: "-l", description: "Read bad block information from the specified file", args: { name: "文件" } },
    { name: "-L", description: "Set the file system volume label", args: { name: "标签" } },
    { name: "-m", description: "Specify the percentage of blocks reserved for the administrator (default 5%)", args: { name: "百分比值" } },
    { name: "-M", description: "Record the last mounted directory" },
    { name: "-q", description: "Suppress all output during execution" },
    { name: "-r", description: "Specify the ext2 file system revision to create" },
    { name: "-R", description: "Set disk array parameters", args: { name: "区块数" } },
    { name: "-S", description: "Write only the superblock and group descriptors without changing the inode table, inode bitmap and block bitmap" },
    { name: "-v", description: "Display detailed information during execution" },
    { name: "-V", description: "Display version information" },
  ],
};
