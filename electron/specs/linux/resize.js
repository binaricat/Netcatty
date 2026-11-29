// Generated from linux-command reference docs; Linux-only.
export default {
  name: "resize",
  description: "Set the size of the terminal window",
  options: [
    { name: "-c", description: "Use C shell commands to change the window size even if the user environment is not C shell" },
    { name: "-s", description: "Set the vertical height and horizontal width of the terminal window", args: { name: "列数 行数" } },
    { name: "-u", description: "Use Bourne shell commands to change the window size even if the user environment is not Bourne shell" },
  ],
};
