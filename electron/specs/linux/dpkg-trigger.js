// Generated from linux-command reference docs; Linux-only.
export default {
  name: "dpkg-trigger",
  description: "Package trigger utility on Debian Linux",
  options: [
    { name: "--check-supported", description: "Check whether the running dpkg supports triggers; a return value of 0 means it does" },
    { name: "--help", description: "Display help information" },
    { name: "--admindir", description: "Set the directory where the dpkg database is located", args: { name: "目录" } },
    { name: "--no-act", description: "For testing only; do not perform any operation" },
    { name: "--by-package", description: "Override the trigger waiter", args: { name: "软件包" } },
  ],
};
