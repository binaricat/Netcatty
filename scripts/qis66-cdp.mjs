#!/usr/bin/env node
// Evaluate one JavaScript expression in the Electron renderer page over the Chrome DevTools
// Protocol and print the JSON result on stdout.
//
// Usage: node scripts/qis66-cdp.mjs <port> <expression-file>
//
// The expression file holds one expression (an IIFE is fine) whose value must be JSON
// serialisable. Used by scripts/qis66-electron-drag-probe.py to read real DOM geometry and
// computed styles while a real mouse drag is in flight.

import { readFile } from 'node:fs/promises';

const [port, exprFile] = process.argv.slice(2);
if (!port || !exprFile) {
  console.error('usage: qis66-cdp.mjs <port> <expression-file>');
  process.exit(2);
}
const expression = await readFile(exprFile, 'utf8');

const deadline = Date.now() + 30000;
let page;
while (!page) {
  try {
    const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
    page = targets.find((t) => t.type === 'page' && t.webSocketDebuggerUrl);
  } catch (_) {
    // renderer not up yet
  }
  if (!page) {
    if (Date.now() > deadline) {
      console.error('no Electron page target');
      process.exit(1);
    }
    await new Promise((r) => setTimeout(r, 250));
  }
}

const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  ws.onopen = resolve;
  ws.onerror = reject;
});
const reply = new Promise((resolve) => {
  ws.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.id === 1) resolve(m);
  };
});
ws.send(JSON.stringify({
  id: 1,
  method: 'Runtime.evaluate',
  params: { expression, returnByValue: true, awaitPromise: true },
}));
const m = await reply;
ws.close();
if (m.result?.exceptionDetails) {
  console.error(JSON.stringify(m.result.exceptionDetails));
  process.exit(1);
}
process.stdout.write(JSON.stringify(m.result?.result?.value ?? null));
