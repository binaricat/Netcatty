// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ssh-agent",
  description: "SSH key manager that holds private keys used for public key authentication",
  options: [
    { name: "-a", description: "Bind the agent to the UNIX-domain socket bind_address", args: { name: "bind_address" } },
    { name: "-c", description: "Generate C-shell style command output" },
    { name: "-d", description: "Debug mode" },
    { name: "-k", description: "Kill the ssh-agent process" },
    { name: "-s", description: "Generate Bourne shell style command output" },
    { name: "-t", description: "Set the maximum lifetime of identities added to the agent", args: { name: "life" } },
  ],
};
