// Generated from linux-command reference docs; Linux-only.
export default {
  name: "mail",
  description: "Send and receive email from the command line",
  options: [
    { name: "-b", description: "Specify the recipient address for blind carbon copy (BCC)", args: { name: "地址" } },
    { name: "-c", description: "Specify the recipient address for carbon copy (CC)", args: { name: "地址" } },
    { name: "-f", description: "Read mail from the specified mail file", args: { name: "邮件文件" } },
    { name: "-i", description: "Do not display messages from the terminal" },
    { name: "-I", description: "Use interactive mode" },
    { name: "-n", description: "Do not use the settings in the mail.rc file" },
    { name: "-N", description: "Do not display mail headers when reading mail" },
    { name: "-s", description: "Specify the subject of the mail", args: { name: "邮件主题" } },
    { name: "-u", description: "Read mail of the specified user account", args: { name: "用户帐号" } },
    { name: "-v", description: "Display detailed information during execution" },
  ],
};
