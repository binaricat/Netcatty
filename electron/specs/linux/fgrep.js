// Generated from linux-command reference docs; Linux-only.
export default {
  name: "fgrep",
  description: "Search files for literal text strings",
  options: [
    { name: "-b", description: "Add the block number of each matching line before it; cannot be used with standard input or piped input" },
    { name: "-c", description: "Display only a count of matching lines" },
    { name: "-e", description: "Specify the pattern; useful when the pattern starts with a hyphen", args: { name: "模式" } },
    { name: "-f", description: "Specify the file containing the strings", args: { name: "StringFile" } },
    { name: "-h", description: "Hide file names when multiple files are processed" },
    { name: "-i", description: "Ignore letter case when comparing" },
    { name: "-l", description: "List only the names of files containing matching lines (once), separated by newlines" },
    { name: "-n", description: "Prefix each line with its relative line number in the file" },
    { name: "-p", description: "Display the entire paragraph containing matching lines, separated by Separator; the default paragraph separator is a blank line", args: { name: "Separator" } },
    { name: "-q", description: "Suppress all output to standard output; exit with status 0 if an input line is selected" },
    { name: "-s", description: "Display only error messages; useful when checking status" },
    { name: "-v", description: "Display all lines except those matching the specified pattern" },
    { name: "-w", description: "Perform a word search" },
    { name: "-x", description: "Display lines that match the pattern exactly, with no extra characters" },
    { name: "-y", description: "Ignore character case when comparing" },
  ],
};
