// Generated from linux-command reference docs; Linux-only.
export default {
  name: "sesearch",
  description: "Query details of SELinux policy rules",
  options: [
    { name: "-a", description: "List all related information for the type or boolean" },
    { name: "-t", description: "Specify the type, e.g. -t httpd_t", args: { name: "type" } },
    { name: "-b", description: "Specify the boolean rule, e.g. -b httpd_enable_ftp_server", args: { name: "boolean" } },
  ],
};
