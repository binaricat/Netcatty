// Fresh Apple Container VM, random loopback port, no host volume or user configuration.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { createServer, connect } from 'node:net';
import { once } from 'node:events';
import { setTimeout as sleep } from 'node:timers/promises';

const cli = (...args) => execFileSync('container', args, {
  encoding: 'utf8', timeout: 20000, stdio: ['ignore', 'pipe', 'pipe'],
});
export async function seriesGuest({ image, digest, args, remotePort, entrypoint, ready }, exercise) {
  const mode = process.argv[2] ?? 'original';
  assert(['original', 'repaired'].includes(mode));
  const binary = process.env.NETCATTY_TEST_BINARY;
  assert(binary && process.env.NETCATTY_SOURCE_PACKAGES);
  const name = 'nc-series-' + randomUUID();
  const [meta] = JSON.parse(cli('image', 'inspect', image));
  assert.equal(meta.configuration.descriptor.digest, digest);
  const host = '127.0.0.1';
  let port, guest;
  const sockets = new Set();
  let connections = 0;
  // Keep the test host restricted to 127.0.0.1. Forward raw bytes solely to
  // the private VM discovered from this run's random container name.
  const proxy = createServer(client => {
    connections++;
    const upstream = connect(remotePort, guest);
    for (const stream of [client, upstream]) {
      sockets.add(stream);
      stream.on('error', () => stream.destroy());
      stream.on('close', () => {
        sockets.delete(stream);
        client.destroy();
        upstream.destroy();
      });
    }
    client.pipe(upstream).pipe(client);
  });
  cli('run', '--name', name, '--cpus', '1', '-m', '1024M', '-d', ...(entrypoint ? ['--entrypoint', entrypoint] : []), image, ...args);
  try {
    const info = JSON.parse(cli('inspect', name))[0];
    guest = Object.values(info).flatMap(v => v?.networks ?? [])
      .find(net => net.network === 'default' && net.ipv4Address)?.ipv4Address.split('/')[0];
    assert.match(guest, /^192\.168\.\d+\.\d+$/);
    proxy.listen(0, host);
    await once(proxy, 'listening');
    port = proxy.address().port;
    const request = (path, options) => fetch('http://' + host + ':' + port + path, {
      signal: AbortSignal.timeout(3000), redirect: 'error', ...options,
    });
    const exec = (...argv) => cli('exec', name, ...argv);
    // Supply ephemeral fixture credentials on stdin, never in process arguments.
    const execInput = (input, ...argv) => {
      try {
        return execFileSync('container', ['exec', '-i', name, ...argv], {
          input, encoding: 'utf8', timeout: 20000, stdio: ['pipe', 'pipe', 'pipe'],
        });
      } catch {
        throw new Error('Private fixture command failed');
      }
    };
    if (ready) await ready(exec);
    else for (let i = 0; i < 100; i++) {
      if (await request('/health').then(r => r.ok || r.status === 401, () => false)) break;
      await sleep(100);
    }
    const workbench = async (config, secrets, test = 'original_workbench') => {
      const run = spawn(binary, ['--ignored', '--exact', '--nocapture', '--test-threads=1',
        'shell::plugin_settings_tests::source_live::' + test], {
        timeout: 150000,
      });
      const closed = once(run, 'close');
      let output = '';
      for (const stream of [run.stdout, run.stderr]) {
        stream.setEncoding('utf8');
        stream.on('data', data => { output += data; });
      }
      run.stdin.end(JSON.stringify({ ...config, host, port }));
      const [status] = await closed;
      const log = secrets.reduce((text, secret) => text.replaceAll(secret, '[redacted]'), output);
      console.log(log);
      assert.equal(status, 0);
      assert.match(log, /test result: ok\. 1 passed;/);
      return log;
    };
    await exercise({ request, mode, workbench, connections: () => connections, exec, execInput });
  } finally {
    proxy.close();
    for (const socket of sockets) socket.destroy();
    cli('stop', name);
    cli('delete', name);
  }
}
