// Generated from linux-command reference docs; Linux-only.
export default {
  name: "modetest",
  description: "Mode test tool for DRM/KMS drivers in libdrm",
  options: [
    { name: "-c", description: "List connectors" },
    { name: "-e", description: "List encoders" },
    { name: "-f", description: "List framebuffers" },
    { name: "-p", description: "List CRTCs and planes" },
    { name: "-P", description: "Set up a plane", args: { name: "plane_id" } },
    { name: "-s", description: "Set a display mode", args: { name: "connector_id" } },
    { name: "-C", description: "Test the hardware cursor" },
    { name: "-v", description: "Test vertical sync page flipping" },
    { name: "-w", description: "Set a property", args: { name: "obj_id" } },
    { name: "-a", description: "Enable atomic mode setting" },
    { name: "-d", description: "Drop master after setting the mode" },
    { name: "-M", description: "Specify the driver module to use", args: { name: "module" } },
    { name: "-D", description: "Specify the device to use", args: { name: "device" } },
  ],
};
