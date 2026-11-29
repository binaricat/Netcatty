// Generated from linux-command reference docs; Linux-only.
export default {
  name: "rename",
  description: "Batch rename files by string substitution",
  options: [
    { name: ["-v","--verbose"], description: "Verbose mode: print the names of successfully renamed files and show which files were renamed" },
    { name: ["-0","--null"], description: "When reading from STDIN, use \\0 as the record separator" },
    { name: ["-n","--nono"], description: "Do nothing: print the names of files to be renamed without renaming them" },
    { name: ["-f","--force"], description: "Overwrite: allow overwriting existing files" },
    { name: ["--path","--fullpath"], description: "Rename the full path, including any directory components (default)" },
    { name: ["-d","--filename","--nopath","--nofullpath"], description: "Do not rename directories: rename only the filename part of the path" },
    { name: ["-h","--help"], description: "Print a summary and the options" },
    { name: ["-m","--man"], description: "Print the manual page" },
    { name: ["-V","--version"], description: "Show the version number" },
    { name: "-e", description: "Expression: code that operates on file names", args: { name: "perlexpr" } },
    { name: "-E", description: "Statement: code that operates on file names, like -e but terminated by ';'", args: { name: "perlexpr" } },
    { name: ["-s","--symlink"], description: "Perform the rename on the symbolic link target" },
  ],
};
