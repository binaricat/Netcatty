// Generated from linux-command reference docs; Linux-only.
export default {
  name: "diff3",
  description: "Compare three files and show where they differ",
  options: [
    { name: "-a", description: "Treat all files as text files and compare them line by line" },
    { name: "-A", description: "Merge the differences between the second and third files into the first file, enclosing conflicting content in brackets" },
    { name: "-B", description: "Same function as -A, but does not display conflicting content" },
    { name: ["-e","--ed"], description: "Generate an '-ed' script to merge the differences between the second and third files into the first file" },
    { name: "--easy-only", description: "Same function as -e except that overlapping changes are not displayed" },
    { name: "-i", description: "For System V compatibility, append 'w' and 'q' commands to the 'ed' script; must be used with -AeExX3 and not with -m" },
    { name: "--initial-tab", description: "Output one TAB character instead of two spaces before normal-format line text, so TAB characters align properly" },
  ],
};
