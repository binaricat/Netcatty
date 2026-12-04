// Generated from linux-command reference docs; Linux-only.
export default {
  name: "gpasswd",
  description: "Management tool for group files under Linux",
  options: [
    { name: "-a", description: "Add a user to the group." },
    { name: "-d", description: "Remove a user from the group." },
    { name: "-A", description: "Specify the group administrator." },
    { name: "-M", description: "Specify the group members; similar in purpose to -A." },
    { name: "-r", description: "Remove the group password." },
    { name: "-R", description: "Restrict joining the group: only its members can join it with newgrp." },
  ],
};
