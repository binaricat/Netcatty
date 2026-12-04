// Generated from linux-command reference docs; Linux-only.
export default {
  name: "dump",
  description: "Back up ext2 or ext3 file systems",
  options: [
    { name: "-0", description: "Backup level (level 0)" },
    { name: "-9", description: "Backup level (level 9)" },
    { name: "-b", description: "Specify the block size in KB", args: { name: "区块大小" } },
    { name: "-B", description: "Specify the number of blocks per backup volume", args: { name: "区块数目" } },
    { name: "-c", description: "Change the preset density and capacity of the backup tape" },
    { name: "-d", description: "Set the tape density in BPI", args: { name: "密度" } },
    { name: "-f", description: "Specify the backup device", args: { name: "设备名称" } },
    { name: "-h", description: "Do not back up files marked \"nodump\" when the backup level is at or above the specified level", args: { name: "层级" } },
    { name: "-n", description: "Notify all users in the \"operator\" group when the backup needs administrator intervention" },
    { name: "-s", description: "Set the backup tape length in feet", args: { name: "磁带长度" } },
    { name: "-T", description: "Specify the time and date of the backup", args: { name: "日期" } },
    { name: "-u", description: "After the backup, record the file system, level, date and time in /etc/dumpdates" },
    { name: "-w", description: "Like -W, but only show the files that need backing up" },
    { name: "-W", description: "Show files that need backing up with their last backup level, time and date" },
  ],
};
