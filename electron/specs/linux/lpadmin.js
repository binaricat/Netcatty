// Generated from linux-command reference docs; Linux-only.
export default {
  name: "lpadmin",
  description: "Configure printers and classes in the CUPS suite",
  options: [
    { name: "-c", description: "Add the printer to a class" },
    { name: "-i", description: "Set a System V style interface script for the printer" },
    { name: "-m", description: "Set a standard System V interface script or PPD file from the mode directory" },
    { name: "-o", description: "Set options for the PPD or the server" },
    { name: "-r", description: "Remove the printer from a class" },
    { name: "-u", description: "Set user-level access control for the printer" },
    { name: "-D", description: "Provide a textual description for the printer" },
    { name: "-E", description: "Allow the printer to accept print jobs" },
    { name: "-L", description: "Provide a textual description for the printer's location" },
    { name: "-P", description: "Specify a PPD description file for the printer" },
    { name: "-p", description: "Specify the name of the printer to configure" },
    { name: "-d", description: "Set the default printer" },
  ],
};
