// Generated from linux-command reference docs; Linux-only.
export default {
  name: "dpkg-divert",
  description: "Create and manage a diversion list in Debian Linux",
  options: [
    { name: "--add", description: "Add a diversion for a file", args: { name: "file" } },
    { name: "--remove", description: "Remove a diversion for a file", args: { name: "file" } },
    { name: "--list", description: "List matching diversions" },
    { name: "--truename", description: "Show the real file name of the diverted file", args: { name: "file" } },
    { name: "--quiet", description: "Quiet mode" },
    { name: "--package", description: "Specify a package whose copy of the file is not diverted (the file is diverted for all other packages)", args: { name: "package" } },
    { name: "--divert", description: "Specify the location where versions of the file provided by other packages are diverted", args: { name: "divert-to" } },
    { name: "--rename", description: "Actually move the file aside (or back); abort if the destination file already exists" },
  ],
};
