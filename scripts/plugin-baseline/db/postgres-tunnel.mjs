// Private keys and known-host records exist only inside the disposable cluster.
// Only one identity and the exact loopback PG port are allowed. The optional
// shared Monitor fixture echoes two fixed markers and never launches a shell.
import { execFileSync } from 'node:child_process';
import { once } from 'node:events';
import { appendFileSync, existsSync, readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { connect } from 'node:net';
import { join, resolve } from 'node:path';

import { collectorsFor, metrics } from '../monitor/collector-fixture.mjs';

export async function startTunnel(root, port, sharedMonitor = false) {
  const sdk = createRequire(resolve(process.env.NETCATTY_HOST_ROOT ?? resolve(import.meta.dirname, '../../..'), 'package.json'));
  const { Server, utils } = sdk('ssh2');
  const approved = sharedMonitor ? collectorsFor(sdk, process.env.NETCATTY_SOURCE_PACKAGES) : null;
  const events = join(root, 'shared-events');
  if (sharedMonitor) writeFileSync(events, '');
  const host = '127.0.0.1';
  for (const name of ['identity', 'host']) {
    execFileSync('ssh-keygen', ['-q', '-t', 'ed25519', '-N', '', '-C', 'temporary', '-f', join(root, name)]);
  }
  const identity = utils.parseKey(readFileSync(join(root, 'identity.pub')));
  const clients = new Set();
  const active = new Set();
  let terminal;
  let databaseClient;
  let terminalClient;
  const stats = {
    active, opened: 0, sent: 0, received: 0, shared: 0, denied: 0,
    connections: 0, shells: 0, echoes: [], concurrent: 0, independent: 0,
    initial: 0, viaTerminal: 0,
    close() {
      if (sharedMonitor) console.log('SSH audit', stats.connections, 'connections,',
        stats.shared, 'shared samples,', stats.independent, 'independent,',
        stats.denied, 'denied,', stats.echoes.length, 'terminal replies');
      for (const socket of active) socket.destroy();
      for (const client of clients) client.end();
      server.close();
    },
  };
  const server = new Server({ hostKeys: [readFileSync(join(root, 'host'))] }, client => {
    clients.add(client);
    stats.connections++;
    const forwarded = new Set();
    if (approved) client.on('ready', () => client.on('session', accept => {
      const session = accept();
      // A terminal started by the host uses its own interactive login.
      // Do not turn an existing plugin tunnel into a terminal session.
      session.on('pty', (allow, reject) => active.size && !forwarded.size ? allow?.() : reject?.());
      session.on('shell', (open, reject) => {
        if (!active.size || forwarded.size || terminal) return reject();
        stats.shells++;
        terminalClient = client;
        terminal = open();
        terminal.on('error', () => terminal?.destroy());
        terminal.on('close', () => { terminal = undefined; });
        let pending = '';
        terminal.on('data', data => {
          pending = (pending + data.toString('ascii')).slice(-128);
          for (const marker of ['before-removal', 'after-removal']) {
            if (pending.includes(marker) && active.size) {
              pending = '';
              stats.echoes.push(marker);
              terminal.write('reply-' + marker + '\r\n');
            }
          }
        });
        terminal.write('fixture-ready\r\n');
      });
      session.on('exec', (open, reject, request) => {
        const kind = approved.get(request.command);
        // Both authenticated clients become eligible for channel reuse.
        // Reject terminal startup probes without executing any commands.
        if (!kind && client === terminalClient) return reject();
        if (!kind || (client !== databaseClient && client !== terminalClient)) {
          stats.denied++;
          return reject();
        }
        const channel = open();
        channel.on('error', () => channel.destroy());
        appendFileSync(events, kind + '\n');
        let reply = '';
        if (kind === 'primary') {
          if (!terminalClient && forwarded.size) stats.initial++;
          if (!active.size) stats.independent++;
          else if (forwarded.size) stats.shared++;
          else stats.viaTerminal++;
          if (terminal && active.size) stats.concurrent++;
          if (existsSync(join(root, 'hold-monitor'))) {
            writeFileSync(join(root, 'monitor-pending'), '');
            channel.once('close', () => {
              if (active.size && terminal && existsSync(events)) writeFileSync(join(root, 'monitor-closed'), '');
            });
            channel.resume();
            return;
          }
          reply = metrics('Disposable SSH', 47, stats.shared + stats.independent + stats.viaTerminal);
        } else if (kind === 'disk') {
          reply = 'DISKS:/:40.0:100.0:40:fs=ext4:/dev/sda1\n';
        }
        channel.write(reply);
        channel.exit(0);
        channel.end();
      });
    }));
    client.on('close', () => {
      clients.delete(client);
      if (sharedMonitor && stats.connections === 2 && !clients.size && existsSync(events)) {
        writeFileSync(join(root, 'ssh-closed'), '');
      }
    });
    client.on('error', () => client.end());
    client.on('authentication', auth => {
      if (auth.method !== 'publickey' || auth.username !== 'testuser'
          || !auth.key.data.equals(identity.getPublicSSH())) return auth.reject(['publickey']);
      if (auth.signature && identity.verify(auth.blob, auth.signature) !== true) return auth.reject();
      auth.accept();
    });
    client.on('ready', () => client.on('tcpip', (accept, reject, info) => {
      if (info.destIP !== host || info.destPort !== port) return reject();
      if (sharedMonitor) {
        databaseClient ??= client;
        // A new test dial after the first worker closes may use either
        // parked client, never a new login or a second live workbench.
        if (databaseClient !== client && (client !== terminalClient || terminal || active.size)) return reject();
      }
      const channel = accept();
      const socket = connect({ host, port });
      active.add(socket);
      forwarded.add(socket);
      socket.on('close', () => forwarded.delete(socket));
      stats.opened++;
      socket.on('close', () => active.delete(socket));
      socket.on('error', () => channel.destroy());
      channel.on('error', () => socket.destroy());
      channel.on('close', () => socket.destroy());
      channel.on('data', bytes => { stats.sent += bytes.length; });
      socket.on('data', bytes => { stats.received += bytes.length; });
      channel.pipe(socket).pipe(channel);
    }));
  });
  server.listen(0, host);
  await once(server, 'listening');
  writeFileSync(join(root, 'port'), String(server.address().port));
  return stats;
}
