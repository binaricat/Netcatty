// Generated from linux-command reference docs; Linux-only.
export default {
  name: "kexec",
  description: "Boot into a new kernel from the currently running kernel",
  options: [
    { name: "-l", description: "Specify the kernel image file" },
    { name: "-e", description: "Allow the currently loaded kernel" },
    { name: "-f", description: "Force an immediate call to the \"kexec\" system call without calling \"shutdown\"" },
    { name: "-t", description: "Specify the type of the new kernel" },
    { name: "-u", description: "Unload the current kexec target kernel" },
  ],
};
