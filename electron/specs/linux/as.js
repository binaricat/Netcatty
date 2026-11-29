// Generated from linux-command reference docs; Linux-only.
export default {
  name: "as",
  description: "Assembler (assembly language compiler)",
  options: [
    { name: "-ac", description: "Ignore failed conditions" },
    { name: "-ad", description: "Ignore debug directives" },
    { name: "-ah", description: "Include high-level source" },
    { name: "-al", description: "Include assembly" },
    { name: "-am", description: "Include macro expansion" },
    { name: "-an", description: "Ignore form processing" },
    { name: "-as", description: "Include symbols" },
    { name: "--alternate", description: "Start in interactive macro mode" },
    { name: "-f", description: "Skip whitespace and comment preprocessing" },
    { name: "-g", description: "Generate debug information" },
    { name: "-J", description: "Do not show warnings for signed overflow" },
    { name: "-L", description: "Keep local symbols in the symbol table" },
    { name: "-o", description: "Specify the object file to generate", args: { name: "file" } },
    { name: "--statistics", description: "Print the maximum space used and total time for assembly" },
  ],
};
