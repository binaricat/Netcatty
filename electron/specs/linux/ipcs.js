// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ipcs",
  description: "Analyze message queues, shared memory, and semaphores",
  options: [
    { name: ["-a","--all"], description: "Show all information (the default)" },
    { name: ["-q","--queues"], description: "Show message queue information" },
    { name: ["-m","--shmems"], description: "Show shared memory information" },
    { name: ["-s","--semaphores"], description: "Show semaphore information" },
    { name: ["-t","--time"], description: "Show the time of the last operation" },
    { name: ["-p","--pid"], description: "Show the PIDs of the creator and the last operator" },
    { name: ["-c","--creator"], description: "Show the creator's and owner's userid and groupid" },
    { name: ["-l","--limits"], description: "Show resource limits" },
    { name: ["-u","--summary"], description: "Show a summary of the current status" },
    { name: "--human", description: "Show sizes in a human-friendly format (e.g. 500K)" },
    { name: ["-b","--bytes"], description: "Show sizes in bytes (only affects the `-l` option)" },
    { name: ["-i","--id"], description: "Show the resource with the specified ID", args: { name: "id" } },
    { name: ["-h","--help"], description: "Display help and exit" },
    { name: ["-V","--version"], description: "Show version information and exit" },
  ],
};
