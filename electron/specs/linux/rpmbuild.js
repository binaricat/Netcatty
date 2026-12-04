// Generated from linux-command reference docs; Linux-only.
export default {
  name: "rpmbuild",
  description: "Create binary and source RPM packages",
  options: [
    { name: "--initdb", description: "Initialize the RPM database" },
    { name: "--rebuilddb", description: "Rebuild the RPM database from the installed package headers" },
    { name: "-ba", description: "Build both binary and source packages" },
    { name: "-bb", description: "Build a binary package" },
    { name: "-bs", description: "Build a source package" },
  ],
};
