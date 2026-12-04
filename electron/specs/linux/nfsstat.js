// Generated from linux-command reference docs; Linux-only.
export default {
  name: "nfsstat",
  description: "List the working status of NFS clients and servers",
  options: [
    { name: "-s", description: "List only NFS server status" },
    { name: "-c", description: "List only NFS client status" },
    { name: "-n", description: "List only NFS status; by default the status of NFS clients and servers is shown" },
    { name: "-2", description: "List only NFS version 2 status" },
    { name: "-3", description: "List only NFS version 3 status" },
    { name: "-4", description: "List only NFS version 4 status" },
    { name: "-m", description: "Print the status of mounted NFS file systems" },
    { name: "-r", description: "Print only RPC status" },
  ],
};
