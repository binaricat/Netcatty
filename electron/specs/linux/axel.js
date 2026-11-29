// Generated from linux-command reference docs; Linux-only.
export default {
  name: "axel",
  description: "A multithreaded download tool.",
  options: [
    { name: ["--max-speed","-s"], description: "Set the maximum speed to x", args: { name: "x" } },
    { name: ["--num-connections","-n"], description: "Set the number of connections to x", args: { name: "x" } },
    { name: ["--output","-o"], description: "Download to local file f", args: { name: "f" } },
    { name: ["--search","-S"], description: "Search for mirrors, optionally specifying x", args: { name: "x" } },
    { name: ["--header","-H"], description: "Add header string x (specify an HTTP header)", args: { name: "x" } },
    { name: ["--user-agent","-U"], description: "Set the user agent (specify an HTTP user agent)", args: { name: "x" } },
    { name: ["--no-proxy","-N"], description: "Do not use a proxy server" },
    { name: ["--quiet","-q"], description: "Quiet mode" },
    { name: ["--verbose","-v"], description: "Show more status information" },
    { name: ["--alternate","-a"], description: "Use the alternate progress indicator" },
    { name: ["--help","-h"], description: "Show help information" },
    { name: ["--version","-V"], description: "Show version information" },
    { name: ["--insecure","-k"], description: "Do not verify SSL certificates" },
  ],
};
