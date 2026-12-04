// Generated from linux-command reference docs; Linux-only.
export default {
  name: "eject",
  description: "Eject removable media devices",
  options: [
    { name: ["-a","--auto"], description: "Control the device's auto-eject feature", args: { name: "开关" } },
    { name: ["-c","--changerslut"], description: "Select the drive in a CD-ROM changer", args: { name: "光驱编号" } },
    { name: ["-d","--default"], description: "Show the default device instead of actually performing the action" },
    { name: ["-f","--floppy"], description: "Eject a removable floppy disk" },
    { name: ["-h","--help"], description: "Display help" },
    { name: ["-n","--noop"], description: "Show the specified device" },
    { name: ["-q","--tape"], description: "Eject a tape" },
    { name: ["-r","--cdrom"], description: "Eject a CD-ROM" },
    { name: ["-s","--scsi"], description: "Eject the device using SCSI commands" },
    { name: ["-t","--trayclose"], description: "Close the CD-ROM tray" },
    { name: ["-v","--verbose"], description: "Show detailed information during execution" },
  ],
};
