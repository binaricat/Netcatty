// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ed",
  description: "Single-line plain text editor",
  options: [
    { name: ["-G","--traditional"], description: "Provide compatibility features" },
    { name: "-p", description: "Specify the prompt string that ed uses in command mode", args: { name: "字符串" } },
    { name: ["-s","--quiet","--silent"], description: "Skip the checks normally performed when opening a file" },
    { name: "--help", description: "Display help" },
    { name: "--version", description: "Display version information" },
  ],
};
