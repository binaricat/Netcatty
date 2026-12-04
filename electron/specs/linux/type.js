// Generated from linux-command reference docs; Linux-only.
export default {
  name: "type",
  description: "Display the type of a specified command",
  options: [
    { name: "-a", description: "Search PATH and show executable paths matching name; without '-p', also show matching aliases, keywords, functions and builtins." },
    { name: "-f", description: "Exclude the search for shell functions." },
    { name: "-p", description: "If 'type -t name' does not return 'file', return nothing; otherwise search PATH and return the executable path." },
    { name: "-P", description: "Even if name is an alias, builtin or function, still search PATH and return the executable path." },
    { name: "-t", description: "Return a single word according to the type of name (alias, keyword, function, builtin, file), otherwise return nothing." },
  ],
};
