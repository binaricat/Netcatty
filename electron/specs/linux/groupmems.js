// Generated from linux-command reference docs; Linux-only.
export default {
  name: "groupmems",
  description: "Manage the members of users' primary groups",
  options: [
    { name: ["-a","--add"], description: "Add a user to the group member list; if /etc/gshadow exists and has no entry for the group, one is created.", args: { name: "user_name" } },
    { name: ["-d","--delete"], description: "Remove a user from the group member list; if /etc/gshadow exists, the user is also removed from the group's member and admin lists.", args: { name: "user_name" } },
    { name: ["-g","--group"], description: "The superuser can specify the group whose member list is modified.", args: { name: "group_name" } },
    { name: ["-l","--list"], description: "List the group members." },
    { name: ["-p","--purge"], description: "Purge all users from the group member list." },
  ],
};
