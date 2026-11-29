// Generated from linux-command reference docs; Linux-only.
export default {
  name: "insmod",
  description: "Load the given module into the kernel",
  options: [
    { name: "-f", description: "Do not check whether the running kernel version matches the module's compile-time version; force loading the module." },
    { name: "-k", description: "Set the module to be unloaded automatically." },
    { name: "-m", description: "Output the module load information." },
    { name: "-o", description: "Specify the module name; the module file's file name can be used.", args: { name: "模块名称" } },
    { name: "-p", description: "Test whether the module can be loaded into the kernel correctly." },
    { name: "-s", description: "Log all information to the system log file." },
    { name: "-v", description: "Display detailed information during execution." },
    { name: "-x", description: "Do not export the module's external symbols." },
    { name: "-X", description: "Export all external symbols of the module; this is the default." },
  ],
};
