// Generated from linux-command reference docs; Linux-only.
export default {
  name: "mtr",
  description: "A simple network diagnostic tool that combines the functions of traceroute and ping",
  options: [
    { name: "-r", description: "Display in report mode" },
    { name: "-c", description: "Size of the data packets to send", args: { name: "大小" } },
    { name: "-n", description: "Do not resolve host names" },
    { name: "-s", description: "Specify the size of ping packets", args: { name: "大小" } },
    { name: "--report", description: "Do not display results dynamically" },
  ],
};
