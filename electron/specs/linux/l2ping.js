// Generated from linux-command reference docs; Linux-only.
export default {
  name: "l2ping",
  description: "Send and receive L2CAP echo requests to test connectivity with a target Bluetooth device",
  options: [
    { name: "-i", description: "Specify the local host controller interface (HCI device) to use; usually hci0 by default", args: { name: "hciX" } },
    { name: "-s", description: "Set the size of the test request payload to send; defaults to 44 bytes", args: { name: "size" } },
    { name: "-c", description: "Set the total number of echo requests (pings) to send", args: { name: "count" } },
    { name: "-t", description: "Set the timeout in seconds", args: { name: "timeout" } },
    { name: "-d", description: "Set the delay in seconds between consecutive pings", args: { name: "delay" } },
    { name: "-f", description: "Flood ping: send packets as fast as possible without waiting for a response between sends" },
    { name: "-r", description: "Reverse ping: listen for requests sent by the target device and reply to them" },
    { name: "-v", description: "Verify that the response payload matches the data sent" },
  ],
};
