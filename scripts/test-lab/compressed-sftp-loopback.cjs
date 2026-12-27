// Node 24: install ssh2@1.17.0 ssh2-sftp-client@12 iconv-lite in a private NODE_PATH.
const assert = require('node:assert/strict');
const { randomUUID } = require('node:crypto');
const { once } = require('node:events');
const { Server, utils } = require('ssh2');
const SftpClient = require('ssh2-sftp-client');
const transfer = require('../../netcatty-ref/electron/bridges/transferBridge.cjs');
const sftpBridge = require('../../netcatty-ref/electron/bridges/sftpBridge.cjs');

module.exports = async function loopback(t) {
  // Protocol paths are opaque map keys. No filesystem or exec requests reach the host.
  const files = new Map();
  const password = randomUUID();
  const keys = utils.generateKeyPairSync('ed25519');
  let written = 0;
  let writes = 0;
  let closed = 0;
  const server = new Server({ hostKeys: [keys.private] }, conn => {
    conn.on('authentication', ctx => ctx.method === 'password' && ctx.password === password
      ? ctx.accept() : ctx.reject()).on('ready', () => {
      conn.on('session', accept => accept().on('sftp', open => {
        const channel = open();
        const stat = (id, name) => files.has(name)
          ? channel.attrs(id, { mode: 0o100600, size: files.get(name).length })
          : channel.status(id, 2);
        channel.on('STAT', stat).on('LSTAT', stat);
        channel.on('OPEN', (id, name) => {
          assert.ok(!files.has(name));
          files.set(name, Buffer.alloc(0));
          channel.handle(id, Buffer.from('upload'));
          channel.on('WRITE', (request, handle, offset, data) => {
            assert.equal(handle.toString(), 'upload');
            // Concurrent requests can arrive before the tail of an earlier chunk.
            const previous = files.get(name);
            const next = Buffer.alloc(Math.max(previous.length, offset + data.length));
            previous.copy(next);
            data.copy(next, offset);
            writes++;
            written += data.length;
            files.set(name, next);
            channel.status(request, 0);
          });
        });
        channel.on('CLOSE', id => { closed++; channel.status(id, 0); });
        channel.on('RENAME', (id, from, to) => {
          if (!files.has(from)) return channel.status(id, 2);
          files.set(to, files.get(from));
          files.delete(from);
          channel.status(id, 0);
        });
        channel.on('REMOVE', (id, name) => channel.status(id, files.delete(name) ? 0 : 2));
      }));
    });
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const client = new SftpClient();
  t.after(async () => {
    await client.end();
    await new Promise(resolve => server.close(resolve));
  });
  await client.connect({ host: '127.0.0.1', port: server.address().port, username: 'lab', password,
    hostVerifier: key => key.equals(utils.parseKey(keys.public).getPublicSSH()) });
  const sftpClients = new Map([['lab', client]]);
  transfer.init({ sftpClients });
  sftpBridge.init({ sftpClients });
  return async (event, payload, progress) => {
    const source = require('node:fs').readFileSync(payload.sourcePath);
    const result = await transfer.startInternalTransfer(event, payload, progress);
    assert.ifError(result.error);
    assert.equal(closed, 1);
    assert.ok(writes > 1);
    assert.equal(written, source.length);
    assert.deepEqual([...files.keys()], [payload.targetPath]);
    assert.deepEqual(files.get(payload.targetPath), source);
    t.diagnostic(`SFTP WRITE ${writes}, ${written} bytes, CLOSE ${closed}, exact archive match`);
    return files.get(payload.targetPath);
  };
};
