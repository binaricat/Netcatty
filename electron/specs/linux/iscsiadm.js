// Generated from linux-command reference docs; Linux-only.
export default {
  name: "iscsiadm",
  description: "Manage iSCSI connections",
  options: [
    { name: ["-m","--mode"], description: "Specify the working mode, e.g. discovery, node, session, discoverydb, host, iface (manage iSCSI network interfaces)", args: { name: "模式" } },
    { name: ["-t","--type"], description: "Specify the type, e.g. sendtargets (or st), isns, fw; only used in discovery mode" },
    { name: ["-T","--targetname"], description: "Specify the target name; only used in node mode" },
    { name: ["-p","--portal"], description: "Specify the target IP; defaults to port 3260 when no port is given; only used in discovery and node modes", args: { name: "ip:port" } },
    { name: ["-l","--login"], description: "Log in to an iSCSI device; only used in discovery and node modes" },
    { name: ["-u","--logout"], description: "Log out from an iSCSI device; only used in node and session modes" },
    { name: ["-I","--interface"], description: "Specify the network interface used for iSCSI operations" },
    { name: ["-P","--print"], description: "Print details; used in discovery, node and session modes", args: { name: "0-4" } },
    { name: ["-s","--stats"], description: "Show session status" },
    { name: ["-h","--help"], description: "Display help" },
    { name: ["-V","--version"], description: "Display version information" },
  ],
};
