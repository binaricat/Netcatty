// Generated from linux-command reference docs; Linux-only.
export default {
  name: "pidstat",
  description: "Monitor the system resource usage of processes",
  options: [
    { name: "-u", description: "Default; show CPU usage statistics for each process" },
    { name: "-r", description: "Show memory usage statistics for each process" },
    { name: "-d", description: "Show I/O usage for each process" },
    { name: "-w", description: "Show context switching for each process" },
    { name: "-t", description: "Show statistics down to the thread level" },
    { name: "-p", description: "Specify the process ID" },
    { name: "-T", description: "Specify what to monitor: TASK reports independent tasks, CHILD reports all threads of a process, ALL reports both", args: { name: "TASK|CHILD|ALL" } },
    { name: "-V", description: "Show the version number" },
    { name: "-h", description: "Display all activities on one line so other programs can parse it easily" },
    { name: "-I", description: "In an SMP environment, show the task's CPU usage divided by the number of cores" },
    { name: "-l", description: "Show the command name and all its arguments" },
  ],
};
