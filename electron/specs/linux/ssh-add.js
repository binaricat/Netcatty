// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ssh-add",
  description: "Add private keys to the ssh-agent cache",
  options: [
    { name: "-D", description: "Delete all keys from ssh-agent" },
    { name: "-d", description: "Remove a key from ssh-agent" },
    { name: "-e", description: "Remove keys provided by the PKCS#11 shared library pkcs11", args: { name: "pkcs11" } },
    { name: "-s", description: "Add keys provided by the PKCS#11 shared library pkcs11", args: { name: "pkcs11" } },
    { name: "-L", description: "Display the public keys in ssh-agent" },
    { name: "-l", description: "Display the keys in ssh-agent" },
    { name: "-t", description: "Set a timeout for loaded keys; ssh-agent unloads them when it expires", args: { name: "life" } },
    { name: "-X", description: "Unlock ssh-agent" },
    { name: "-x", description: "Lock ssh-agent" },
  ],
};
