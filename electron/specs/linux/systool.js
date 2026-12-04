// Generated from linux-command reference docs; Linux-only.
export default {
  name: "systool",
  description: "Display information about devices in the system based on bus, class, and topology",
  options: [
    { name: "-a", description: "Show the attributes of the requested resource" },
    { name: "-b", description: "Show information about the specified bus", args: { name: "总线" } },
    { name: "-c", description: "Show information about the specified class", args: { name: "class" } },
    { name: "-d", description: "Show devices only" },
    { name: "-h", description: "Display command usage" },
    { name: "-m", description: "Show information about the specified module", args: { name: "模块名称" } },
    { name: "-p", description: "Show the absolute “sysfs” path of the resource" },
    { name: "-v", description: "Show all attributes" },
    { name: "-A", description: "Show the attribute values of the requested resource", args: { name: "属性" } },
    { name: "-D", description: "Show driver information only" },
    { name: "-P", description: "Show the parent class of the device" },
  ],
};
