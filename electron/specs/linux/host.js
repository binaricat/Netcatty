// Generated from linux-command reference docs; Linux-only.
export default {
  name: "host",
  description: "A common domain name lookup tool used to test whether the DNS system is working properly",
  options: [
    { name: "-a", description: "Display detailed DNS information." },
    { name: "-c", description: "Specify the query type; the default is `IN`.", args: { name: "类型" } },
    { name: "-C", description: "Query the complete SOA record of the specified host." },
    { name: "-r", description: "Do not use recursive queries when looking up a domain." },
    { name: "-t", description: "Specify the type of domain information to query.", args: { name: "类型" } },
    { name: "-v", description: "Display detailed information about command execution." },
    { name: "-w", description: "If the name server gives no answer, wait indefinitely until it responds." },
    { name: "-W", description: "Specify the maximum lookup time; exit if the name server does not answer within it.", args: { name: "时间" } },
    { name: "-4", description: "Use IPv4." },
    { name: "-6", description: "Use IPv6." },
  ],
};
