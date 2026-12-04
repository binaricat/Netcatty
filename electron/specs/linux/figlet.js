// Generated from linux-command reference docs; Linux-only.
export default {
  name: "figlet",
  description: "Convert a string into ASCII art text",
  options: [
    { name: "-w", description: "Limit the output width; the default is '80'", args: { name: "width" } },
    { name: "-c", description: "Center the output" },
    { name: "-f", description: "Specify the font; the default is 'standard'", args: { name: "font" } },
    { name: "-k", description: "Keep the spaces between characters" },
    { name: "-t", description: "Align the width to the current terminal width; this takes priority over -w" },
    { name: "-v", description: "Display version information" },
  ],
};
