// Generated from linux-command reference docs; Linux-only.
export default {
  name: "vgreduce",
  description: "Remove physical volumes from a volume group",
  options: [
    { name: "-a", description: "Remove all empty physical volumes if none are specified on the command line" },
    { name: "--removemissing", description: "Remove missing physical volumes from the volume group to restore it to a normal state" },
  ],
};
