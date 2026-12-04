// Generated from linux-command reference docs; Linux-only.
export default {
  name: "apropos",
  description: "Search the whatis database for a string",
  options: [
    { name: ["-d","--debug"], description: "Output debugging information" },
    { name: ["-v","--verbose"], description: "Output verbose warning messages" },
    { name: ["-r","--regex"], description: "Interpret each keyword as a regular expression (default); match manual page names and descriptions" },
    { name: ["-w","--wildcard"], description: "Interpret each keyword as a shell-style wildcard" },
    { name: ["-e","--exact"], description: "Match each keyword exactly against manual page names and descriptions" },
    { name: ["-a","--and"], description: "Show only manual pages and descriptions matching all keywords; by default any keyword can match" },
    { name: ["-l","--long"], description: "Do not truncate output to the terminal width" },
    { name: ["-s","--section"], description: "Search only the specified manual section", args: { name: "section" } },
    { name: ["-m","--systems"], description: "Search manual pages for other operating systems", args: { name: "system" } },
    { name: ["-M","--manpath"], description: "Search other colon-separated manual page hierarchies; overrides the $MANPATH environment variable", args: { name: "path" } },
    { name: ["-L","--locale"], description: "Provide a locale string to temporarily change localization information (including $LC_MESSAGE and $LANG)", args: { name: "locale" } },
    { name: ["-C","--config-file"], description: "Use the specified user configuration file instead of the default ~/.manpath", args: { name: "file" } },
    { name: ["-h","--help"], description: "Print help information and exit" },
    { name: ["-V","--version"], description: "Print version information and exit" },
  ],
};
