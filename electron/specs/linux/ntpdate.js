// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ntpdate",
  description: "Set the date and time using the Network Time Protocol (NTP)",
  options: [
    { name: "-a", description: "Use Keyid to authenticate all packets", args: { name: "Keyid" } },
    { name: "-b", description: "Step the clock by calling the settimeofday subroutine" },
    { name: "-d", description: "Debug mode: show what ntpdate would do without changing the clock, using an unprivileged port" },
    { name: "-e", description: "Specify the authentication processing delay in seconds", args: { name: "AuthenticationDelay" } },
    { name: "-k", description: "Specify the file containing keys instead of the default /etc/ntp.keys", args: { name: "KeyFile" } },
    { name: "-o", description: "Specify the NTP version used for outgoing packets (1, 2 or 3; default 3)", args: { name: "Version" } },
    { name: "-p", description: "Set the number of samples taken from each server (1 to 8; default 4)", args: { name: "Samples" } },
    { name: "-s", description: "Log via the syslog facility instead of standard output; useful when run from cron" },
    { name: "-t", description: "Set the response timeout, rounded to a multiple of 0.2 seconds (default 1 second)", args: { name: "TimeOut" } },
    { name: "-u", description: "Send packets from an unprivileged port, useful behind a firewall that blocks inbound privileged-port traffic" },
    { name: "-q", description: "Query only; do not set the time" },
  ],
};
