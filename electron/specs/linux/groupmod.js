// Generated from linux-command reference docs; Linux-only.
export default {
  name: "groupmod",
  description: "Modify group definitions on the system",
  options: [
    { name: ["-a","--append"], description: "Used with -U to append the given users to the existing member list instead of overwriting it (the default)." },
    { name: ["-g","--gid"], description: "Set the GID; must be a unique non-negative integer (unless -o is used); members using it as primary group are updated automatically.", args: { name: "GID" } },
    { name: ["-n","--new-name"], description: "Set the new group name.", args: { name: "name" } },
    { name: "-o", description: "Allow setting a duplicate GID." },
    { name: ["-p","--password"], description: "Set the group password as a crypt hash (or edit /etc/gshadow); used with newgrp by non-members, now discouraged.", args: { name: "password" } },
    { name: ["-U","--users"], description: "Comma-separated user list that replaces the group members; with -a it is appended to the existing list instead.", args: { name: "users" } },
  ],
};
