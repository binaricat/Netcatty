// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ldconfig",
  description: "Command for managing dynamic shared libraries",
  options: [
    { name: ["-v","--verbose"], description: "Show the directories being scanned, the shared libraries found, and the names of links created" },
    { name: "-n", description: "Scan only directories given on the command line, not the defaults (/lib, /usr/lib) or those in /etc/ld.so.conf" },
    { name: "-N", description: "Do not rebuild the cache file (/etc/ld.so.cache); unless -X is given, links are still updated" },
    { name: "-X", description: "Do not update file links; unless -N is given, the cache file is still updated" },
    { name: "-f", description: "Specify the dynamic linker configuration file; defaults to /etc/ld.so.conf", args: { name: "CONF" } },
    { name: "-C", description: "Specify the cache file to generate; defaults to /etc/ld.so.cache", args: { name: "CACHE" } },
    { name: "-r", description: "Change the application root to ROOT (via chroot); the config file becomes ROOT/etc/ld.so.conf", args: { name: "ROOT" } },
    { name: "-l", description: "Enter expert mode requiring manual link setup; not needed by ordinary users" },
    { name: ["-p","--print-cache"], description: "Print the names of all shared libraries stored in the current cache file" },
    { name: ["-c","--format"], description: "Specify the cache file format: old, new, or compat (default)", args: { name: "FORMAT" } },
    { name: "-V", description: "Print ldconfig version information and exit" },
    { name: ["--help","--usage"], description: "Print help information and exit" },
  ],
};
