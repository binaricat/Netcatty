// Generated from linux-command reference docs; Linux-only.
export default {
  name: "grub2-set-default",
  description: "Set the default boot kernel of the system",
  options: [
    { name: ["-h","--help"], description: "Print this message and exit" },
    { name: ["-v","--version"], description: "Print the version information and exit" },
    { name: "--boot-directory", description: "Expect GRUB images under DIR/grub2 instead of the /boot/grub2 directory", args: { name: "DIR" } },
  ],
};
