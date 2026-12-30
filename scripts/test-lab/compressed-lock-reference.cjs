// node --test scripts/test-lab/compressed-lock-reference.cjs (Node 24, POSIX tar)
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { spawn } = require('node:child_process');
const test = require('node:test');
const bridge = require('../../netcatty-ref/electron/bridges/compressUploadBridge.cjs');

for (const action of ['resume', 'cancel']) {
  test(`pause queued extraction then ${action}`, { timeout: 10000 }, async t => {
    const root = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'compressed-lock-'));
    t.after(() => fs.rmSync(root, { recursive: true, force: true }));
    const folderPath = path.join(root, 'folder');
    const targetPath = path.join(root, 'remote');
    fs.mkdirSync(folderPath);
    fs.mkdirSync(targetPath);
    const data = require('node:crypto').randomBytes(100000);
    fs.writeFileSync(path.join(folderPath, 'data'), data);
    const output = path.join(targetPath, 'folder', 'data');
    const queued = Promise.withResolvers();
    const paused = Promise.withResolvers();
    const release = Promise.withResolvers();
    const trace = [];
    const wire = process.env.NETCATTY_LAB_SFTP === '1'
      ? await require('./compressed-sftp-loopback.cjs')(t) : null;
    let archive;
    const client = {
      writable: true,
      exec(command, callback) {
        if (command !== 'tar --version') {
          assert.ok(command.includes(archive));
          trace.push(command.startsWith('rm -f ') ? 'cleanup' : 'extract');
        }
        const child = spawn('/bin/sh', ['-c', command], { cwd: root });
        callback(null, child);
        child.stdout.on('data', data => child.emit('data', data));
      },
    };
    bridge._resetCompressionSupportCacheForTests();
    bridge.init({
      sftpClients: new Map([['lab', { client, __netcattyEndpointKey: 'lab' }]]),
      transferBridge: {
        acquireTransferSessionLeases: () => ['lab'],
        releaseTransferSessionLeases() {},
        async startInternalTransfer(event, payload, progress) {
          archive = payload.targetPath;
          assert.equal(path.dirname(archive), targetPath);
          // Materialize only the received bytes for the separate local exec fixture.
          if (wire) fs.writeFileSync(archive, await wire(event, payload, progress));
          else fs.copyFileSync(payload.sourcePath, archive);
          return { success: true };
        },
        broadcastGlobalTransferEvent({ type, phase, transferred, totalBytes }) {
          if (type === 'progress' && phase === 'extracting') {
            const percent = 100 * transferred / totalBytes;
            trace.push(`extracting:${percent}`);
            if (percent === 90) queued.resolve();
          } else if (type !== 'progress') {
            trace.push(type);
            if (type === 'paused') paused.resolve();
          }
        },
      },
    });
    const handlers = new Map();
    bridge.registerHandlers({ handle: (name, fn) => handlers.set(name, fn) });
    const call = name => handlers.get(`netcatty:compress:${name}`)(
      { sender: { id: 1, send() {} } },
      { compressionId: action, folderPath, targetPath, sftpId: 'lab', folderName: 'folder', totalBytes: data.length },
    );
    const key = bridge._resolveCompressionTargetKeyForTests('lab', targetPath, 'folder');
    const owner = bridge._runWithCompressionTargetLockForTests(key, null, () => release.promise);
    t.after(() => release.resolve());
    const upload = call('start');
    await Promise.race([queued.promise, upload.then(result => assert.fail(JSON.stringify(result)))]);
    assert.equal((await call('pause')).deferred, true);
    assert.ok(fs.existsSync(archive));
    assert.ok(!fs.existsSync(output));
    if (action === 'cancel') {
      await call('cancel');
      assert.equal((await upload).error, 'Upload cancelled');
      trace.push('returned');
    }
    trace.push('unlock');
    release.resolve();
    await owner;
    if (action === 'resume') {
      await Promise.race([paused.promise, upload.then(result => assert.fail(JSON.stringify(result)))]);
      assert.deepEqual(fs.readFileSync(output), data);
      assert.equal((await call('resume')).success, true);
      assert.equal((await upload).success, true);
    } else {
      // The cancelled waiter's tail settles asynchronously after its predecessor.
      await new Promise(resolve => setImmediate(resolve));
      assert.ok(!fs.existsSync(output));
    }
    t.diagnostic(`${trace.join(' > ')}; archive remains: ${fs.existsSync(archive)}`);
    assert.equal(bridge._getCompressionTargetLockCountForTests(), 0);
    assert.equal(fs.existsSync(archive), action === 'cancel');
    assert.deepEqual(trace, ['started', 'extracting:90', 'pausing', ...(action === 'cancel'
      ? ['cancelled', 'returned', 'unlock']
      : ['unlock', 'extract', 'paused', 'resumed', 'extracting:95', 'cleanup', 'extracting:100', 'completed'])]);
  });
}
