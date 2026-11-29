// Generated from linux-command reference docs; Linux-only.
export default {
  name: "groupadd",
  description: "Create a new group",
  options: [
    { name: "-g", description: "Specify the ID of the new group." },
    { name: "-r", description: "Create a system group, whose group ID is below 500." },
    { name: "-K", description: "Override the configuration file \"/etc/login.defs\"." },
    { name: "-o", description: "Allow adding a group with a non-unique group ID." },
  ],
};
