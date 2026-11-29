// Generated from linux-command reference docs; Linux-only.
export default {
  name: "declare",
  description: "Declare variables and set or display their values and attributes",
  options: [
    { name: "-f", description: "Restrict the operation or display to function names and function definitions" },
    { name: "-F", description: "Display only function names (with line numbers and source files in debug mode)" },
    { name: "-g", description: "Create global variables when used in a shell function; otherwise ignored" },
    { name: "-p", description: "Display the attributes and value of each name" },
    { name: "-a", description: "Create an array (if supported)" },
    { name: "-A", description: "Create an associative array (if supported)" },
    { name: "-i", description: "Add the integer attribute" },
    { name: "-l", description: "Add the lowercase attribute; the variable's value is converted to lowercase" },
    { name: "-n", description: "Add the nameref attribute (if that option exists)" },
    { name: "-r", description: "Add the readonly attribute" },
    { name: "-t", description: "Add the trace attribute" },
    { name: "-u", description: "Add the uppercase attribute; the variable's value is converted to uppercase" },
    { name: "-x", description: "Add the export attribute" },
  ],
};
