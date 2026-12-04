// Generated from linux-command reference docs; Linux-only.
export default {
  name: "seinfo",
  description: "Query how many related rules the SELinux policy provides",
  options: [
    { name: "-A", description: "List all SELinux information such as status, rule booleans, identities, roles, and types" },
    { name: "-t", description: "List all SELinux type kinds" },
    { name: "-r", description: "List all SELinux role kinds" },
    { name: "-u", description: "List all SELinux user identity kinds" },
    { name: "-b", description: "List all rule kinds (booleans)" },
  ],
};
