"use strict";
// usage: node electron-txt-ref.cjs ELECTRON_SOURCE RAW_IN FORMAT OUT
const path = require("node:path");
const fs = require("node:fs");
const [, , source, rawIn, format, out] = process.argv;
const manager = require(path.join(source, "electron/bridges/sessionLogStreamManager.cjs"));
const bytes = fs.readFileSync(rawIn);
const text = bytes.toString("utf8");
fs.mkdirSync(path.dirname(out), { recursive: true });
const r = manager.startStreamToFile("ref", {
  filePath: out,
  format,
  hostLabel: "QIS21 ssh auto",
  startTime: 1700000000000,
  timestampsEnabled: false,
  timestampProvider: () => 1700000000000,
});
if (!r.ok) throw Error(JSON.stringify(r));
const chunk = Number(process.env.CHUNK || 0);
if (chunk > 0) {
  for (let i = 0; i < text.length; i += chunk) manager.appendData("ref", text.slice(i, i + chunk));
} else {
  manager.appendData("ref", text);
}
manager.stopStream("ref", r.token);
setTimeout(() => {
  console.log("written", out, fs.statSync(out).size);
}, 300);
