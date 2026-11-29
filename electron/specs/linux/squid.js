// Generated from linux-command reference docs; Linux-only.
export default {
  name: "squid",
  description: "The Squid server daemon",
  options: [
    { name: "-d", description: "Send information of the specified debug level to the standard error device" },
    { name: "-f", description: "Use the specified configuration file instead of the default one" },
    { name: "-k", description: "Send a command to the Squid server" },
    { name: "-s", description: "Enable syslog logging" },
    { name: "-z", description: "Create the cache directories" },
    { name: "-C", description: "Do not catch fatal signals" },
    { name: "-D", description: "Do not perform DNS parameter tests" },
    { name: "-N", description: "Run in non-daemon mode" },
    { name: "-X", description: "Force full debug mode" },
  ],
};
