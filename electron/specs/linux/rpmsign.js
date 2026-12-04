// Generated from linux-command reference docs; Linux-only.
export default {
  name: "rpmsign",
  description: "A signature management tool for RPM packages",
  options: [
    { name: "--addsign", description: "Add a signature to a package" },
    { name: "--checksig", description: "Verify package signatures" },
    { name: "--delsign", description: "Delete package signatures" },
    { name: "--import", description: "Import a public key" },
    { name: "--resign", description: "Re-sign a package" },
    { name: "--nodigest", description: "Do not verify the package digest" },
    { name: "--nosignature", description: "Do not verify the package signature" },
  ],
};
