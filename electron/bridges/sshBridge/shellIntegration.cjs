"use strict";

const fs = require("node:fs");
const path = require("node:path");
const { remoteSoftwareRequiresSingleChannel } = require("../../../domain/singleChannelSshBanner.shared.cjs");

function shouldIntegrateShell(options, conn) {
  const banner = conn?._remoteVer || "";
  return options.sshShellIntegration === true
    && !options.skipShellPidDiscovery && !options.singleChannelSsh
    && !remoteSoftwareRequiresSingleChannel(banner)
    && !/OpenSSH_for_Windows|JumpServer|KoKo/i.test(banner)
    && typeof conn?.exec === "function";
}

let command;
function buildShellIntegrationCommand() {
  if (!command) {
    const script = fs.readFileSync(path.join(__dirname, "../shellIntegration/ssh.sh"), "utf8")
      .replace(/\r\n/g, "\n");
    // Constant script only. Host settings and user input never enter the command.
    command = "exec /bin/sh -c '" + script.replace(/'/g, "'\\''") + "'";
  }
  return command;
}

module.exports = { shouldIntegrateShell, buildShellIntegrationCommand };
