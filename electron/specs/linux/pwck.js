// Generated from linux-command reference docs; Linux-only.
export default {
  name: "pwck",
  description: "Verify the integrity of the contents and format of system authentication files",
  options: [
    { name: "-q", description: "Report error messages only" },
    { name: "-s", description: "Sort the files /etc/passwd and /etc/shadow by user ID" },
    { name: "-r", description: "Run the command in read-only mode" },
    { name: "-R", description: "Check password files in the specified chroot environment" },
  ],
};
