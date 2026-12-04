// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ulimit",
  description: "Control the resources available to the shell",
  options: [
    { name: "-a", description: "Display the current resource limit settings." },
    { name: "-c", description: "Set the maximum size of core files, in blocks.", args: { name: "core文件上限" } },
    { name: "-d", description: "Set the maximum size of the process data segment, in KB.", args: { name: "数据节区大小" } },
    { name: "-e", description: "Default process scheduling priority; smaller values mean higher priority." },
    { name: "-f", description: "Set the maximum file size that the shell can create, in blocks.", args: { name: "文件大小" } },
    { name: "-H", description: "Set a hard resource limit, i.e. the limit set by the administrator." },
    { name: "-m", description: "Set the upper limit of usable memory, in KB.", args: { name: "内存大小" } },
    { name: "-n", description: "Set the maximum number of files that can be open at the same time.", args: { name: "文件数目" } },
    { name: "-p", description: "Set the pipe buffer size, in units of 512 bytes.", args: { name: "缓冲区大小" } },
    { name: "-s", description: "Set the upper limit of the stack, in KB.", args: { name: "堆叠大小" } },
    { name: "-S", description: "Set a soft resource limit." },
    { name: "-t", description: "Set the upper limit of CPU time, in seconds.", args: { name: "CPU时间" } },
    { name: "-u", description: "Set the maximum number of processes a user can open.", args: { name: "程序数目" } },
    { name: "-v", description: "Set the upper limit of usable virtual memory, in KB.", args: { name: "虚拟内存大小" } },
  ],
};
