// Generated from linux-command reference docs; Linux-only.
export default {
  name: "chage",
  description: "Modify the validity period of accounts and passwords",
  options: [
    { name: "-m", description: "Minimum number of days between password changes; zero means the password can be changed at any time", args: { name: "天数" } },
    { name: "-M", description: "Maximum number of days a password remains valid", args: { name: "天数" } },
    { name: "-w", description: "Number of days before password expiry that the user receives a warning", args: { name: "天数" } },
    { name: "-E", description: "Date when the account expires; after this day the account cannot be used", args: { name: "日期" } },
    { name: "-d", description: "Date of the last password change", args: { name: "日期" } },
    { name: "-I", description: "Inactive period; if the password has been expired for this many days, the account becomes unusable", args: { name: "天数" } },
    { name: "-l", description: "List current settings; lets unprivileged users see when their password or account expires" },
  ],
};
