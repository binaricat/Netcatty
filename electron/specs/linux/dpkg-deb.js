// Generated from linux-command reference docs; Linux-only.
export default {
  name: "dpkg-deb",
  description: "Package management tool for Debian Linux",
  options: [
    { name: "-c", description: "List the files contained in the package" },
    { name: "-e", description: "Extract the control information" },
    { name: "-f", description: "Print the field contents to standard output" },
    { name: "-x", description: "Extract the files in the package to the specified directory" },
    { name: "-X", description: "Extract the files in the package to the specified directory and show the detailed extraction process" },
    { name: ["-W","--show"], description: "Show package information in the --showformat format (package name and version by default)", args: { name: "archive" } },
    { name: ["-I","--info"], description: "Show the package summary and its control file contents", args: { name: "archive" } },
    { name: "-R", description: "Extract the control information and the archive's manifest files" },
    { name: "-b", description: "Create a Debian package" },
  ],
};
