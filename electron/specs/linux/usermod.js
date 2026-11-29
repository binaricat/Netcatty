// Generated from linux-command reference docs; Linux-only.
export default {
  name: "usermod",
  description: "Modify the basic information of a user",
  options: [
    { name: "-c", description: "Change the comment field of the user account", args: { name: "备注" } },
    { name: "-d", description: "Change the user's login directory; only updates the entry in /etc/passwd, does not create the new directory, usually used with -m", args: { name: "登入目录" } },
    { name: "-m", description: "Move the user's home directory to a new location; cannot be used alone, usually used with -d" },
    { name: "-e", description: "Change the expiration date of the account", args: { name: "有效期限" } },
    { name: "-f", description: "Change how many days after the password expires the account is closed", args: { name: "缓冲天数" } },
    { name: "-g", description: "Change the group the user belongs to", args: { name: "群组" } },
    { name: "-G", description: "Change the supplementary groups the user belongs to", args: { name: "群组" } },
    { name: "-l", description: "Change the user account name", args: { name: "帐号名称" } },
    { name: "-L", description: "Lock the user's password, making it invalid" },
    { name: "-s", description: "Change the shell the user uses after logging in", args: { name: "shell" } },
    { name: "-u", description: "Change the user ID", args: { name: "uid" } },
    { name: "-U", description: "Unlock the user's password" },
  ],
};
