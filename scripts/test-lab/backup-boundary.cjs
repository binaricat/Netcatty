// node backup-boundary.cjs <trusted Netcatty checkout with both tags>
const {execFileSync} = require('node:child_process');
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict');
const crypto = require('node:crypto');
const REFS = {
  'v1.2.3': '739a304dfb69bd86500a279b3ca5c931482aeaa3',
  'v1.2.4': 'de311c138e764ae40756b285c905b1ede93f0648',
};
function resolveReleaseRef(repo, tag) {
  const pinned = REFS[tag];
  assert.ok(pinned, `unknown release tag: ${tag}`);
  try {
    const resolved = execFileSync('git', ['-C', repo, 'rev-parse', '--verify', `${tag}^{commit}`], {encoding:'utf8', stdio:['ignore','pipe','ignore']}).trim();
    assert.equal(resolved, pinned, `${tag} commit mismatch`);
    return tag;
  } catch {
    const resolved = execFileSync('git', ['-C', repo, 'rev-parse', '--verify', `${pinned}^{commit}`], {encoding:'utf8'}).trim();
    assert.equal(resolved, pinned);
    return pinned;
  }
}
async function check(tag) {
  const ref = resolveReleaseRef(process.argv[2], tag);
  const source = execFileSync('git', ['-C', process.argv[2], 'show', `${ref}:electron/bridges/vaultBackupBridge.cjs`], {encoding:'utf8'});
  const mod = {};
  new Function('module','require',source)(mod,require);
  const root = fs.mkdtempSync(path.join(require('node:os').tmpdir(),'nc-boundary-'));
  try {
    const app = {getPath:()=>root};
    // Opaque tokens, not a simulation of any platform cipher.
    const tokens = new Map();
    const service = (store) => mod.exports.createVaultBackupService({app,safeStorage:{
      isEncryptionAvailable:()=>true,
      encryptString(value){const id=crypto.randomBytes(32);store.set(id.toString('hex'),value);return id},
      decryptString(id){const value=store.get(id.toString('hex'));if(!value)throw Error('unavailable');return value}
    }});
    const a=service(tokens), b=service(new Map());
    const payload={hosts:[{id:'j',password:'fixture-jump'},{id:'h',hostChain:{type:'hosts',hostIds:['j']},identityId:'i',proxyProfileId:'p',future:{n:7}}],
      identities:[{id:'i',keyId:'k',password:'fixture-id'}],keys:[{id:'k',privateKey:'fixture-key',passphrase:'fixture-pass'}],
      proxyProfiles:[{id:'p',config:{type:'socks5',host:'proxy.invalid',port:1080,password:'fixture-proxy'}}],knownHosts:[{id:'kh'}],futureRoot:[42]};
    await a.createBackup({payload});
    const rows=await b.listBackups();assert.equal(rows.length,1);
    const opts={id:rows[0].id};assert.ok(opts.id);
    await assert.rejects(b.readBackup(opts),/VAULT_BACKUP_DECRYPT_FAILED/);
    assert.deepEqual((await a.readBackup(opts)).payload,payload);
    console.log(tag,'list B OK; read B rejected; read A exact');
  } finally {fs.rmSync(root,{recursive:true,force:true})}
}
(async()=>{for(const tag of ['v1.2.3','v1.2.4'])await check(tag)})();
