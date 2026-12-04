// Generated from linux-command reference docs; Linux-only.
export default {
  name: "look",
  description: "Display lines in a file that begin with a specified string",
  options: [
    { name: "-a", description: "Use an alternative dictionary file web2, which is also located in the /usr/dict directory" },
    { name: "-d", description: "Compare only English letters and digits and ignore everything else" },
    { name: "-f", description: "Ignore differences in character case" },
    { name: "-t", description: "Set the terminating string", args: { name: "字尾字符串" } },
  ],
};
