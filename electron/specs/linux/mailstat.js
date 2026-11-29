// Generated from linux-command reference docs; Linux-only.
export default {
  name: "mailstat",
  description: "Display the status of incoming mail",
  options: [
    { name: "-k", description: "Keep the mail log file intact; do not truncate it" },
    { name: "-l", description: "Display mail status in long format" },
    { name: "-m", description: "Merge any error messages into a single line" },
    { name: "-o", description: "Use the old mail log file" },
    { name: "-t", description: "Display mail status in a concise format" },
    { name: "-s", description: "Produce no output if there is no mail" },
  ],
};
