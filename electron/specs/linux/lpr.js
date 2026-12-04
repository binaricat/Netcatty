// Generated from linux-command reference docs; Linux-only.
export default {
  name: "lpr",
  description: "Send files to a specified printer for printing",
  options: [
    { name: "-E", description: "Force encryption when connecting to the print server" },
    { name: "-H", description: "Specify an optional print server" },
    { name: "-C", description: "Specify the name of the print job" },
    { name: "-P", description: "Specify the target printer that receives the print job" },
    { name: "-U", description: "Specify an optional user name" },
    { name: "-h", description: "Turn off banner printing" },
    { name: "-m", description: "Send E-mail after printing is complete" },
    { name: "-r", description: "Delete the file after printing is complete" },
  ],
};
