// Generated from linux-command reference docs; Linux-only.
export default {
  name: "jwhois",
  description: "A whois client service",
  options: [
    { name: "--version", description: "Display the version number and patch level" },
    { name: "--help", description: "Display this help" },
    { name: ["-v","--verbose"], description: "Verbose debug output" },
    { name: ["-c","--config"], description: "Use FILE as the configuration file", args: { name: "FILE" } },
    { name: ["-h","--host"], description: "Explicitly query HOST", args: { name: "HOST" } },
    { name: ["-n","--no-redirect"], description: "Disable content redirection" },
    { name: ["-s","--no-whoisservers"], description: "Disable whois-servers.net service support" },
    { name: ["-a","--raw"], description: "Disable reformatting of the query result" },
    { name: ["-i","--display-redirections"], description: "Display all redirects instead of hiding them" },
    { name: ["-p","--port"], description: "Use port number PORT (in conjunction with HOST)", args: { name: "PORT" } },
    { name: ["-r","--rwhois"], description: "Force an rwhois query to be made" },
    { name: "--rwhois-display", description: "Set the display option in rwhois queries", args: { name: "DISPLAY" } },
    { name: "--rwhois-limit", description: "Set the maximum number of matches to return", args: { name: "LIMIT" } },
  ],
};
