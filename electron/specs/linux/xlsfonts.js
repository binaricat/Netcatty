// Generated from linux-command reference docs; Linux-only.
export default {
  name: "xlsfonts",
  description: "List the fonts used by the X Server",
  options: [
    { name: "-l", description: "List font properties in addition to font names" },
    { name: "-ll", description: "Similar in effect to \"l\" but displays more detailed information" },
    { name: "-lll", description: "Similar in effect to \"ll\" but displays even more detailed information" },
    { name: "-m", description: "When used with \"-l\", also lists the lower and upper limits of font sizes" },
    { name: "-n", description: "Set the number of columns displayed per row", args: { name: "显示栏位数" } },
    { name: "-o", description: "List the font list in OpenFont form" },
    { name: "-u", description: "List fonts without sorting them by name" },
    { name: "-w", description: "Set the maximum number of characters per column", args: { name: "每列字符数" } },
  ],
};
