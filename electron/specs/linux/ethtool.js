// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ethtool",
  description: "Display or modify the configuration of an Ethernet card",
  options: [
    { name: "-a", description: "Show the status (on or off) of the NIC's RX, TX and autonegotiation modules" },
    { name: "-A", description: "Set the status (on or off) of the NIC's RX, TX and autonegotiation modules" },
    { name: "-c", description: "Display the coalesce information of the specified Ethernet card" },
    { name: "-C", description: "Change the coalesce settings of the specified Ethernet card" },
    { name: "-g", description: "Display the RX/TX ring parameter information of the specified Ethernet card" },
    { name: "-G", description: "Change the RX/TX ring settings of the specified Ethernet card" },
    { name: "-i", description: "Show NIC driver information such as driver name and version" },
    { name: "-d", description: "Show the register dump; some NIC drivers do not support this option" },
    { name: "-e", description: "Show the EEPROM dump; some NIC drivers do not support this option" },
    { name: "-E", description: "Modify bytes in the NIC EEPROM" },
    { name: "-k", description: "Show the NIC offload parameter states (on or off), including rx-checksumming, tx-checksumming, etc." },
    { name: "-K", description: "Change the NIC offload parameter states" },
    { name: "-p", description: "Identify the physical port of an ethX by blinking its LED; N is the blink duration in seconds", args: { name: "N" } },
    { name: "-r", description: "Restart auto-negotiation if the auto-negotiation module is on" },
    { name: "-S", description: "Show NIC- and driver-specific statistics such as bytes received/sent and broadcast packets received/sent" },
    { name: "-t", description: "Run a NIC self-test in either offline or online mode" },
    { name: "-s", description: "Change some NIC settings, including speed, half/full duplex mode, MAC address, etc." },
  ],
};
