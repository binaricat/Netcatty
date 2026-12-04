// Generated from linux-command reference docs; Linux-only.
export default {
  name: "nmcli",
  description: "Address configuration tool",
  options: [
    { name: ["-t","--terse"], description: "Terse output" },
    { name: ["-p","--pretty"], description: "Pretty output" },
    { name: ["-m","--mode"], description: "Output mode", args: { name: "tabular|multiline" } },
    { name: ["-f","--fields"], description: "Specify the fields to output", args: { name: "field1,field2,...|all|common" } },
    { name: ["-e","--escape"], description: "Escape column separators in values", args: { name: "yes|no" } },
    { name: ["-n","--nocheck"], description: "Do not check nmcli and NetworkManager versions" },
    { name: ["-a","--ask"], description: "Ask for missing parameters" },
    { name: ["-w","--wait"], description: "Set the timeout for waiting for operations to finish", args: { name: "seconds" } },
    { name: ["-v","--version"], description: "Show program version" },
    { name: ["-h","--help"], description: "Print this help" },
  ],
};
