// Generated from linux-command reference docs; Linux-only.
export default {
  name: "history",
  description: "Display or manipulate the history list",
  options: [
    { name: "-c", description: "Clear the history list" },
    { name: "-d", description: "Delete the record at offset: positive counts from the start, negative counts back from the end", args: { name: "offset" } },
    { name: "-a", description: "Append the current session's history lines to the history file" },
    { name: "-n", description: "Append history lines not yet read from the history file to the current history list" },
    { name: "-r", description: "Read the history file and append its contents to the history list" },
    { name: "-w", description: "Append the current history list to the history file and append those entries to the history list" },
    { name: "-p", description: "Perform history expansion on each arg and display the result on standard output without storing it in the history list" },
    { name: "-s", description: "Append each arg as a single entry to the history list" },
  ],
};
