// Generated from linux-command reference docs; Linux-only.
export default {
  name: "htpasswd",
  description: "Built-in Apache web server tool for creating and updating password files for basic authentication",
  options: [
    { name: "-c", description: "Create a new encrypted (password) file." },
    { name: "-n", description: "Do not update the file; only print the encrypted username and password to the screen." },
    { name: "-m", description: "Encrypt the password with MD5 (the default)." },
    { name: "-d", description: "Encrypt the password with the CRYPT algorithm." },
    { name: "-p", description: "Do not encrypt the password; use a plain-text password." },
    { name: "-s", description: "Encrypt the password with the SHA algorithm." },
    { name: "-b", description: "Supply the username and password on the command line instead of at the prompts." },
    { name: "-D", description: "Delete the specified user." },
  ],
};
