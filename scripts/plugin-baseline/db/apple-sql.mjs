// Alternative to Docker for the pinned ARM64 SQL images.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { createServer, createConnection, isIPv4 } from 'node:net';
import { setTimeout as sleep } from 'node:timers/promises';
import { Worker, parentPort, workerData } from 'node:worker_threads';

// The native test blocks the main thread. Forward only to this disposable
// VM's private endpoint, not an address supplied by the plugin.
if (parentPort && workerData?.address) {
  const server = createServer(client => {
    const remote = createConnection(workerData.internal, workerData.address);
    client.on('error', () => client.destroy()).on('close', () => remote.destroy());
    remote.on('error', () => remote.destroy()).on('close', () => client.destroy());
    client.pipe(remote).pipe(client);
  });
  server.listen(0, '127.0.0.1', () => parentPort.postMessage(server.address().port));
}

export async function localSql({ image, internal, command, vars, readyStarRocks }, config, transport, run) {
  assert.equal(process.platform, 'darwin');
  assert.equal(config.host, '127.0.0.1');
  const name = 'nc-sql-' + randomBytes(8).toString('hex');
  const sockets = new Set();
  const cli = (args, env = {}) => execFileSync('container', args, {
    env: { ...process.env, ...env }, encoding: 'utf8', timeout: 30000,
    stdio: ['ignore', 'pipe', 'pipe'],
  }).trim();
  // Pull before creating the network. A cold download may exceed the
  // shorter deadline used for readiness checks and container operations.
  try { cli(['image', 'inspect', 'docker.io/' + image]); }
  catch {
    execFileSync('container', ['image', 'pull', '--arch', 'arm64', 'docker.io/' + image],
      { timeout: 1200000, stdio: 'inherit' });
  }
  const starrocks = config.engine === 'starrocks';
  const gauss = config.engine === 'opengauss';
  const kwdb = config.engine === 'kwdb';
  const readiness = gauss
    ? ['su', '-', 'omm', '-c', 'gsql -d postgres -p 5432 -c "SELECT 1"']
    : [kwdb ? '/kaiwudb/bin/kwbase' : '/cockroach/cockroach',
      'sql', '--insecure', '--host=127.0.0.1', '-e', 'SELECT 1'];
  const cleanup = () => {
    for (const socket of sockets) socket.destroy();
    try { cli(['stop', name]); } finally { cli(['network', 'delete', name]); }
  };
  // Keep unauthenticated single-node servers inside a private VM.
  // No host port is published. Only our loopback worker forwards SQL.
  cli(['network', 'create', '--internal', name]);
  try {
    cli(['run', '--rm', '-d', '--name', name, '--network', name, '--cpus', '2', '--memory', starrocks ? '4G' : '2G',
      ...(kwdb ? ['--workdir', '/kaiwudb/bin'] : []), ...(gauss ? ['--shm-size', '256M'] : []),
      ...Object.keys(vars).flatMap(k => ['-e', k]), 'docker.io/' + image, ...command], vars);
  } catch (error) {
    cli(['network', 'delete', name]);
    throw error;
  }
  const interrupt = () => { cleanup(); process.exit(130); };
  process.once('SIGINT', interrupt);
  process.once('SIGTERM', interrupt);
  let worker;
  try {
    for (let i = 0; i < 90; i++) {
      await sleep(1000);
      try {
        if (gauss && cli(['exec', name, 'cat', '/proc/1/comm']) !== 'gaussdb') continue;
        if (starrocks) {
          if (!readyStarRocks(cli, name)) continue;
        } else {
          cli(['exec', name, ...readiness]);
        }
      } catch { continue; }
      const [vm] = JSON.parse(cli(['inspect', name]));
      const address = vm.status.networks[0].ipv4Address.split('/')[0];
      assert(isIPv4(address));
      worker = new Worker(new URL(import.meta.url), { workerData: { address, internal }, execArgv: [] });
      const [port] = await once(worker, 'message', { signal: AbortSignal.timeout(5000) });
      return await run({ ...config, port, tlsMode: 'disable', timeoutMs: 15000 },
        transport(port, sockets), () => assert.equal(sockets.size, 0));
    }
    throw Error(config.engine + ' failed to become ready');
  } finally {
    process.off('SIGINT', interrupt);
    process.off('SIGTERM', interrupt);
    await worker?.terminate();
    cleanup();
  }
}
