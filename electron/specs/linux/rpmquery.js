// Generated from linux-command reference docs; Linux-only.
export default {
  name: "rpmquery",
  description: "Query package information from the RPM database",
  options: [
    { name: "-qf", description: "Query the package that owns the specified file" },
    { name: "-q", description: "Query whether the specified package is installed" },
    { name: "-qc", description: "Query the configuration files in a package" },
    { name: "-qd", description: "Query the documentation files in a package" },
    { name: "-qi", description: "Query basic information about a package" },
  ],
};
