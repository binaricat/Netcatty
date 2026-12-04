// Generated from linux-command reference docs; Linux-only.
export default {
  name: "exportfs",
  description: "Manage the list of NFS shared file systems",
  options: [
    { name: "-a", description: "Export or unexport all directories" },
    { name: "-o", description: "Specify a list of export options, similar to those described in exports(5)", args: { name: "options" } },
    { name: "-i", description: "Ignore the /etc/exports file and use only default and command-line options" },
    { name: "-r", description: "Re-export all directories, syncing /var/lib/nfs/xtab with /etc/exports and removing no-longer-valid kernel entries" },
    { name: "-u", description: "Unexport one or more directories" },
    { name: "-f", description: "In new mode, flush anything outside the kernel export table; active clients get mountd's new exports on their next request" },
    { name: "-v", description: "Verbose output; show what is being done when exporting or unexporting, and show options when listing current shares" },
  ],
};
