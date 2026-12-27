// Synthetic loopback filesystem. Only allow the fixed fixture and its copy names.
const { Server, utils } = require('ssh2');
const fs = require('node:fs');
const { randomUUID } = require('node:crypto');
const scenario = process.env.NETCATTY_EDITOR_SCENARIO;
const encodingCase = /^(latin1|utf8)-(open|edit)$/.test(scenario);
const file = scenario === 'narrow-remote'
  ? 'report' + 'abcdefghij'.repeat(16) + 'LAST.txt' : encodingCase ? 'é.txt' : 'remote.txt';
fs.writeFileSync(file, '\ufeffone\r\ntwo\r\n', { flag: 'wx' });
fs.chmodSync(file, 0o640);
const host = {
  id: 'fixture', label: 'Q62', hostname: '127.0.0.1', protocol: 'ssh', tags: [],
  username: 'lab', authMethod: 'password', password: randomUUID(),
};

function serve(s, client) {
  const copy = new RegExp('^/' + file.replace('.', '[.]') + '[.]copy(?:-[0-9a-f]{32})?$');
  const handles = new Map();
  const log = op => fs.appendFileSync('events', op + '\n');
  let listed = false;
  const attrs = dir => ({
    mode: dir ? 0o40755 : fs.statSync(file).mode, uid: 1, gid: 1,
    size: dir ? 0 : fs.statSync(file).size, atime: 1700000000, mtime: 1700000000,
  });
  const entry = (name, dir) => [{ filename: name, longname: name, attrs: attrs(dir) }];
  function stat(id, path) {
    if (path === '/' || path === '.') s.attrs(id, attrs(true));
    else if (path === '/' + file) s.attrs(id, attrs(false));
    else if (copy.test(path) && fs.existsSync(path.slice(1))) {
      const st = fs.lstatSync(path.slice(1));
      s.attrs(id, { mode: st.mode, size: st.size });
    }
    else s.status(id, 2);
  }
  s.on('REALPATH', id => s.name(id, entry('/', true)));
  s.on('STAT', stat).on('LSTAT', stat);
  s.on('FSTAT', (id, handle) => {
    const output = handles.get(handle.toString());
    if (!output) return s.attrs(id, attrs(handle.toString() === 'dir'));
    const st = fs.fstatSync(output.fd);
    s.attrs(id, { mode: st.mode, size: st.size });
  });
  for (const op of ['SETSTAT', 'REMOVE', 'RENAME', 'EXTENDED'])
    s.on(op, () => { throw Error(`Unexpected ${op}`); });
  s.on('OPENDIR', (id, path) => {
    if (encodingCase) fs.appendFileSync('paths', `list ${path}\n`);
    listed = false;
    s.handle(id, Buffer.from('dir'));
  });
  s.on('READDIR', id => {
    if (listed) s.status(id, 1);
    else s.name(id, entry(file, false));
    listed = true;
  });
  s.on('OPEN', (id, path, flags, attrs) => {
    if (encodingCase) fs.appendFileSync('paths', `open ${path}\n`);
    if (path === '/' + file && flags === 1) return s.handle(id, Buffer.from('read'));
    if (!copy.test(path) || flags !== 43 || attrs.mode !== 0o600) throw Error('Expected exclusive private copy');
    const mode = fs.readFileSync('mode', 'utf8').trim();
    const name = path.slice(1);
    log(`${mode} ${name}`);
    if (mode === 'deny') return s.status(id, 3, 'Permission denied');
    if (mode === 'race') {
      fs.writeFileSync(name, 'other writer', { flag: 'wx' });
      fs.chmodSync(name, 0o640);
    }
    if (fs.existsSync(name)) return s.status(id, 4, 'File exists');
    const fd = fs.openSync(name, 'wx+', 0o600);
    if (mode === 'unsafe') fs.fchmodSync(fd, 0o644);
    handles.set(name, { fd, mode });
    s.handle(id, Buffer.from(name));
  });
  s.on('READ', (id, handle, offset, length) => {
    const output = handles.get(handle.toString());
    const data = fs.readFileSync(output ? handle.toString() : file).subarray(offset, offset + length);
    if (output?.mode === 'corrupt') data[0] ^= 1;
    if (data.length) s.data(id, data);
    else s.status(id, 1);
  });
  s.on('WRITE', (id, handle, offset, data) => {
    const { fd, mode } = handles.get(handle.toString());
    log('write');
    fs.writeSync(fd, data, 0, mode === 'fail' ? 5 : data.length, offset);
    if (mode === 'fail') return s.status(id, 4, 'Write failed');
    s.status(id, 0);
  });
  s.on('CLOSE', (id, handle) => {
    const output = handles.get(handle.toString());
    if (output) {
      fs.closeSync(output.fd);
      handles.delete(handle.toString());
      log('close');
      if (output.mode === 'close') return s.status(id, 4, 'Flush failed');
      if (output.mode === 'drop') return client.end();
    }
    s.status(id, 0);
  });
}

const server = new Server({ hostKeys: [utils.generateKeyPairSync('ed25519').private] }, client => {
  client.on('error', err => console.error(err.message));
  client.on('authentication', auth => {
    if (auth.method === 'password' && auth.username === host.username && auth.password === host.password)
      auth.accept();
    else auth.reject(['password']);
  });
  client.on('ready', () => client.on('session', accept => {
    accept().on('sftp', open => serve(open(), client));
  }));
});
server.listen(0, host.hostname, () => {
  host.port = server.address().port;
  console.log(JSON.stringify(host));
});
