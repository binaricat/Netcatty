// Node 22.12+, trusted Electron checkout with both tags. No Electron process.
const fs = require('node:fs'), path = require('node:path'), os = require('node:os');
const {execFileSync} = require('node:child_process');
const assert = require('node:assert/strict');
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'nc-assembly-'));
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
async function run(tag) {
  const ref = resolveReleaseRef(process.argv[2], tag);
  const read = file => execFileSync('git', ['-C', process.argv[2], 'show', `${ref}:${file}`], {encoding:'utf8'});
  const src = read('application/syncPayload.ts');
  const app = read('application/app/AppSideEffects.tsx');
  assert.match(app, /return buildLocalVaultPayloadAsync\([\s\S]*?groupConfigs,\s*},\s*effectivePortForwardingRules,/);
  const extract = (text, name) => {
    const start = text.indexOf(`function ${name}(`);
    assert.ok(start >= 0, name);
    return text.slice(start, text.indexOf('\n}', start) + 2);
  };
  const rules = read('domain/portForwardingPersistence.ts');
  const code = ['toPersistedPortForwardingRule','toPersistedPortForwardingRules'].map(n=>extract(rules,n))
    .concat(['sanitizePortForwardingRulesForSync','collectLocalAiSessions','collectLocalBackupSettings',
      'buildVaultSyncPayload','buildLocalVaultPayload'].map(n=>extract(src,n)),
      'async '+extract(src,'buildLocalVaultPayloadAsync').replace("await import('./pluginSyncSidecarBridge')",'{collectPluginSyncSidecarsFromHost:async()=>undefined}'));
  const file = path.join(root,tag+'.mts');
  const bridge = {};
  new Function('module',read('electron/bridges/credentialBridge.cjs'))(bridge);
  const fields = [1,2,3].map(n => bridge.exports.encryptCredentialValue(require('node:crypto').randomUUID(), {
    isEncryptionAvailable:()=>true, encryptString:()=>Buffer.from([n])
  }));
  assert.ok(fields.every(value=>value.startsWith('enc:v1:')));
  fs.writeFileSync(file, code.join('\n')+`
    const field=n=>${JSON.stringify(fields)}[n-1];
    const absent=()=>undefined,
      readArraySetting=k=>k==='providers'?[{id:'same',name:'Fixture',providerId:'openai',baseURL:'https://source.invalid',apiKey:field(1),customHeaders:{'X-Test':field(2)}}]:undefined,
      readRecordSetting=k=>k==='search'?{providerId:'tavily',apiHost:'https://search.invalid',apiKey:field(3)}:undefined,
      getCachedHostBrowserBookmarks=absent, collectHostBrowserBookmarks=absent,
      localStorageAdapter={read:absent}, SYNC_STORAGE_KEYS={}, STORAGE_KEY_AI_PROVIDERS='providers', STORAGE_KEY_AI_WEB_SEARCH='search',
      collectSyncableSettings=absent, readMonitorPanels=()=>[], sanitizeHostsForSync=h=>h,
      latestAISessionsSnapshot=[{id:'chat',messages:[],deviceState:{fixture:42}}];
    const vault={hosts:[{id:'j',hostname:'jump.invalid',label:'Jump',password:'marker-j'},
      {id:'h',hostname:'target.invalid',label:'Target',group:'Fleet',tags:['blue'],lastConnectedAt:123,
       hostChain:{hostIds:['j']},identityId:'i',proxyProfileId:'p'}],
      keys:[{id:'k',type:'ED25519',label:'test',privateKey:'marker-k',passphrase:'marker-pass',created:1,category:'key',source:'imported'}],
      identities:[{id:'i',username:'demo',label:'id',authMethod:'key',keyId:'k',password:'marker-i',created:1}],
      proxyProfiles:[{id:'p',label:'proxy',createdAt:1,config:{type:'socks5',host:'proxy.invalid',port:1080,password:'marker-p'}}],
      knownHosts:[{id:'kh',hostname:'jump.invalid',port:22,keyType:'ssh-ed25519',publicKey:'synthetic',discoveredAt:1}],
      groupConfigs:[{path:'Fleet',username:'demo'}],customGroups:['Fleet'],notes:[],noteGroups:[],snippets:[],snippetPackages:[],futureRoot:42};
    const normal=await buildLocalVaultPayloadAsync(vault,[{id:'f',label:'Tunnel',type:'dynamic',localPort:1081,
      bindAddress:'127.0.0.1',hostId:'h',createdAt:1,status:'active',error:'void',lastUsedAt:1}]);
    const partial=buildLocalVaultPayload({...vault,groupConfigs:undefined});
    console.log(JSON.stringify({normal,partial}));`);
  const {normal,partial}=JSON.parse(execFileSync(process.execPath,['--experimental-strip-types',file],{encoding:'utf8'}));
  for(const key of ['hosts','keys','identities','groupConfigs','customGroups','portForwardingRules']) assert.ok(Array.isArray(normal[key]));
  const [forward]=normal.portForwardingRules;
  assert.equal(forward.status,'inactive');
  assert.ok(!('error' in forward) && !('lastUsedAt' in forward));
  assert.ok(!('futureRoot' in normal) && !('groupConfigs' in partial) && !('portForwardingRules' in partial));
  const mod={}; new Function('module','require',read('electron/bridges/vaultBackupBridge.cjs'))(mod,require);
  const dir=path.join(root,tag);fs.mkdirSync(dir);
  let encoded;
  const service=mod.exports.createVaultBackupService({app:{getPath:()=>dir},safeStorage:{
    isEncryptionAvailable:()=>true,encryptString(value){encoded=value;return Buffer.from('token')},
    decryptString(token){assert.equal(token.toString(),'token');return encoded}
  }});
  await service.createBackup({payload:normal,reason:'before_restore'});
  const [row]=await service.listBackups();
  assert.deepEqual((await service.readBackup({id:row.id})).payload,normal);
  const folder=path.join(dir,'vault-backups');
  const record=JSON.parse(fs.readFileSync(path.join(folder,fs.readdirSync(folder)[0])));
  return {record,encoded};
}
(async()=>{try {for(const tag of ['v1.2.3','v1.2.4']) console.log(JSON.stringify(await run(tag)))}
  finally {fs.rmSync(root,{recursive:true,force:true})}})();
