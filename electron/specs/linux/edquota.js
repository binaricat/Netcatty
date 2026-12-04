// Generated from linux-command reference docs; Linux-only.
export default {
  name: "edquota",
  description: "Edit disk quotas for a specified user or workgroup",
  options: [
    { name: "-u", description: "Set user quotas; this is the default" },
    { name: "-g", description: "Set group quotas" },
    { name: "-p", description: "Apply the quota settings of a source user to other users or groups", args: { name: "源用户名称" } },
    { name: "-t", description: "Set the grace period" },
  ],
};
