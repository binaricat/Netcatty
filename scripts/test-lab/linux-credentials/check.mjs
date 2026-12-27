import {execFileSync, spawn, spawnSync} from 'node:child_process'
import {once} from 'node:events'
import {setTimeout as delay} from 'node:timers/promises'
import {randomBytes,generateKeyPairSync,createHash} from 'node:crypto'
import fs from 'node:fs'
import assert from 'node:assert/strict'
import {isDeepStrictEqual} from 'node:util'

assert(process.getuid() === 65534 && process.cwd() === '/home/lab' && process.env.HOME === process.cwd())
const kde=process.argv[2]==='kde'
const swap=process.argv[2]==='candidate-swap'
const history=['history','history-empty','history-before','history-lost','history-locked'].includes(process.argv[2])
const retryOnly=process.argv[2]==='candidate-retry'
const totpLab=process.argv[2]==='candidate-totp'
const lockLab=process.argv[2]==='app-lock'
const lockedImport=['candidate-locked-import','candidate-locked-interrupt'].includes(process.argv[2])
const downgrade=process.argv[2]==='candidate-downgrade' || lockLab || lockedImport || totpLab
assert(kde || swap || history || retryOnly || downgrade || ['baseline','candidate','candidate-kde','candidate-revoke'].includes(process.argv[2]))
if(process.argv[2]==='candidate-kde') Object.assign(process.env,{XDG_CURRENT_DESKTOP:'KDE',KDE_SESSION_VERSION:'5',KDE_FULL_SESSION:'true'})
assert(fs.readFileSync('/proc/1/comm','utf8').trim()==='bash')
assert(process.env.DBUS_SESSION_BUS_ADDRESS?.startsWith('unix:path=/tmp/'))
assert(!fs.existsSync('/run/user') && fs.readdirSync('/home').join() === 'lab')
assert(fs.readFileSync('/proc/net/dev','utf8').trim().split('\n').slice(2).every(line=>line.trim().startsWith('lo:')))
const unlock = randomBytes(32).toString('hex')
function unlockLogin() {
  execFileSync('gnome-keyring-daemon', ['--unlock','--components=secrets','--control-directory=/run/lab/keyring'], {input:unlock, stdio:['pipe','ignore','ignore']})
}
if(!kde) unlockLogin()
const bus = (...args) => execFileSync('busctl',['--user',...args],{encoding:'utf8'}).trim()
const service = 'org.freedesktop.secrets'
const login = '/org/freedesktop/secrets/collection/login'
const prop = (path,iface,name) => bus('get-property',service,path,'org.freedesktop.Secret.'+iface,name)
if(!kde) assert(prop(login,'Collection','Locked') === 'b false')

async function electron(expression, store='gnome-libsecret') {
  if(kde) return evaluate(spawn('/tmp/lab/opt/Netcatty/netcatty',['--remote-debugging-port=9333'],{stdio:'ignore'}),expression)
  return forced(expression,store)
}
async function forced(expression,store) {
  const app = spawn('/tmp/lab/opt/Netcatty/netcatty',['--remote-debugging-port=9333','--password-store='+store],{stdio:'ignore'})
  return evaluate(app,expression)
}
async function evaluate(app,expression) {
  const exit = once(app,'exit')
  let page
  for(let i=0;i<100 && !page;i++) {
    await delay(200)
    assert(app.exitCode === null && !app.signalCode, 'release startup')
    const pages = await fetch('http://127.0.0.1:9333/json').then(r=>r.json()).catch(()=>[])
    page = pages.find(p=>p.type==='page' && p.url.startsWith('app://netcatty/'))
  }
  assert(page,'release origin')
  await delay(1800)
  const ws = new WebSocket(page.webSocketDebuggerUrl)
  await once(ws,'open')
  ws.send(JSON.stringify({id:1,method:'Runtime.evaluate',params:{expression,awaitPromise:true,returnByValue:true}}))
  const reply = await new Promise(resolve=>ws.onmessage=e=>{
    const data=JSON.parse(e.data)
    if(data.id===1) resolve(data.result?.result?.value)
  })
  await delay(1500)
  ws.send(JSON.stringify({id:2,method:'Browser.close'}))
  assert((await exit)[0]===0,'Electron exit')
  return reply
}
const secret = ()=>'nc-lab-'+randomBytes(20).toString('hex')
const passphrase=secret()
const {privateKey}=generateKeyPairSync('rsa',{modulusLength:2048,
  privateKeyEncoding:{type:'pkcs8',format:'pem',cipher:'aes-256-cbc',passphrase}})
const values=[secret(),privateKey,passphrase,secret(),secret()]
const source='config/netcatty'
const native='data/netcatty-gpui'
const candidate=process.argv[2].startsWith('candidate')

async function fixture(mode, expected, saved, provider) {
  const name = key=>`netcatty_${key}_v1`
  const read = key=>JSON.parse(localStorage.getItem(name(key)))[0]
  if(mode==='totp-read') {
    const rows=JSON.parse(localStorage.getItem(name('hosts')))
    const t=rows.find(h=>h.id==='target'),s=rows.find(h=>h.id==='service')
    if(rows.length!==3 || t.identityFileId!=='k' || t.hostChain.hostIds.join()!=='jump' || s.identityId!=='i' || s.proxyProfileId!=='p') return false
    for(const [i,h] of [t,s].entries()) {
      const c=h.totp
      if(c.autoSubmit!==(i===1) || c.promptPattern!=='^Token:$' || !c.uri.startsWith('enc:v1:') ||
        atob(c.uri.slice(7)).slice(0,3)!=='v11' || await netcatty.credentialsDecrypt(c.uri)!==expected[i+5]) return false
    }
    return true
  }
  if(mode==='downgrade') {
    const hosts=JSON.parse(localStorage.getItem(name('hosts')))
    const identities=JSON.parse(localStorage.getItem(name('identities')))
    const target=hosts.find(h=>h.id==='target'), svc=hosts.find(h=>h.id==='service')
    const key=read('keys'), proxy=read('proxy_profiles')
    if(hosts.find(h=>h.id==='added')?.futureField?.label!=='保留🔒') return false
    if(hosts.length!==4 || identities.length!==2 || target.hostChain.hostIds.join()!=='jump' ||
      target.identityFileId!==key.id || svc.proxyProfileId!==proxy.id || svc.identityId!=='i' ||
      hosts.find(h=>h.id==='jump').label!=='Edited relay' || hosts.find(h=>h.id==='added').hostname!=='added.invalid') return false
    const original=[key.privateKey,key.passphrase,identities.find(i=>i.id==='i').password,proxy.config.password]
    for(const [i,v] of original.entries()) if(await netcatty.credentialsDecrypt(v)!==expected[i+1]) return false
    const check=async (key,id,index)=>{
      const row=JSON.parse(localStorage.getItem(name(key))).find(r=>r.id===id)
      if(!row) return 'absent'
      if(!row.password) return 'empty'
      const value=await netcatty.credentialsDecrypt(row.password)
      return value===saved[index]?'current':value===expected[0]?'original':'other'
    }
    return {passwords:[await check('hosts','jump',0),await check('hosts','added',1),await check('identities','added-identity',2)],
      rules:JSON.parse(localStorage.getItem(name('port_forwarding'))), tunnels:await netcatty.listPortForwards()}
  }
  if(mode==='read-backup') {
    const list=await netcatty.listVaultBackups()
    const {payload}=await netcatty.readVaultBackup({id:list[0].id})
    const s=payload.settings
    if(s.theme!=='dark'||s.noteFontSize!==19||s.terminalFontSize!==undefined) return false
    if(provider.length) {
      const p=s.ai.providers[0]
      const fields=[p.apiKey,p.customHeaders['X-Test'],s.ai.webSearchConfig.apiKey]
      for(const [i,v] of fields.entries()) if(await netcatty.credentialsDecrypt(v)!==provider[i]) return false
    }
    return payload.hosts[0].label==='Restored relay' && payload.hosts[0].password===saved[0]
  }
  if(mode==='read') {
    const key=read('keys')
    const hosts=JSON.parse(localStorage.getItem(name('hosts')))
    const target=hosts.find(h=>h.id==='target')
    const svc=hosts.find(h=>h.id==='service')
    if(hosts.find(h=>h.id==='jump')?.label!=='jump') return false
    if(target.identityFileId!==key.id || target.hostChain.hostIds.join()!=='jump' ||
       svc.identityId!==read('identities').id || svc.proxyProfileId!==read('proxy_profiles').id) return false
    const fields=[hosts.find(h=>h.id==='jump').password,key.privateKey,key.passphrase,read('identities').password,read('proxy_profiles').config.password]
    for(const [i,v] of fields.entries()) if(await netcatty.credentialsDecrypt(v)!==expected[i]) return false
    return true
  }
  const encrypted=[]
  for(const value of expected) {
    const v=await netcatty.credentialsEncrypt(value)
    if(v===value) return 'unprotected'
    if(!v.startsWith('enc:v1:')) return 'unexpected format'
    if(atob(v.slice(7)).slice(0,3)!==(mode==='basic'?'v10':'v11')) return 'wrong backend'
    encrypted.push(v)
  }
  const host=id=>({id,label:id,hostname:id+'.invalid',port:22,username:'lab',os:'linux',tags:[],protocol:'ssh'})
  // Synthetic unsupported envelope, never persist the basic backend's plaintext fallback.
  if(mode==='v10-placeholder') encrypted[0]='enc:v1:'+btoa('v10'+'\0'.repeat(16))
  const write=(key,rows)=>localStorage.setItem(name(key),JSON.stringify(rows))
  write('keys',[{id:'k',label:'lab',category:'key',source:'imported',type:'RSA',created:1,
    privateKey:encrypted[1],passphrase:encrypted[2],savePassphrase:true}])
  write('identities',[{id:'i',label:'service',username:'svc',authMethod:'password',password:encrypted[3],created:1}])
  write('proxy_profiles',[{id:'p',label:'relay',createdAt:1,config:{type:'socks5',host:'relay.invalid',port:1080,username:'lab',password:encrypted[4]}}])
  write('hosts',[{...host('jump'),authMethod:'password',savePassword:true,password:mode==='broken'?encrypted[0].slice(0,-7):encrypted[0]},
    {...host('target'),authMethod:'key',identityFileId:mode==='missing'?'absent':'k',hostChain:{hostIds:['jump']}},
    {...host('service'),identityId:'i',proxyProfileId:'p'}])
  if(mode==='totp' || mode==='totp-broken') {
    const rows=JSON.parse(localStorage.getItem(name('hosts')))
    for(const [i,h] of rows.slice(1).entries()) {
      const uri=encrypted[5+i]
      h.totp={uri:mode==='totp-broken' && i===1?uri.slice(0,-7):uri,autoSubmit:i===1,promptPattern:'^Token:$'}
    }
    write('hosts',rows)
  }
  if(mode==='backup') {
    const rows=k=>JSON.parse(localStorage.getItem(name(k)))
    const payload={hosts:rows('hosts'),keys:rows('keys'),identities:rows('identities'),proxyProfiles:rows('proxy_profiles'),groupConfigs:[],customGroups:[],portForwardingRules:[],syncedAt:Date.now()}
    payload.settings={theme:'dark',noteFontSize:19,ai:{globalPermissionMode:'auto',commandBlocklist:[]}}
    if(provider.length) {
      const fields=[]
      for(const value of provider) {
        const v=await netcatty.credentialsEncrypt(value)
        if(!v.startsWith('enc:v1:') || atob(v.slice(7)).slice(0,3)!=='v11') return false
        fields.push(v)
      }
      payload.settings.ai.providers=[{id:'lab-one',providerId:'openai',baseUrl:'https://one.invalid/v1',apiKey:fields[0],customHeaders:{'X-Test':fields[1]}}]
      payload.settings.ai.webSearchConfig={providerId:'tavily',apiHost:'https://search.invalid',apiKey:fields[2]}
    }
    payload.hosts[0].label='Restored relay'
    payload.hosts[0].password=saved[0]
    payload.keys[0].privateKey=saved[1]
    payload.keys[0].passphrase=saved[2]
    payload.identities[0].password=saved[3]
    payload.proxyProfiles[0].config.password=saved[4]
    const r=await netcatty.createVaultBackup({payload})
    if(!r.created) return false
    const list=await netcatty.listVaultBackups()
    if(JSON.stringify((await netcatty.readVaultBackup({id:list[0].id})).payload)!==JSON.stringify(payload)) return false
    payload.hosts[0].label='Alternate copy'
    if(provider.length) payload.settings.ai.providers=[{id:'lab-one',providerId:'openai',baseUrl:'https://two.invalid/v1'}]
    if(!(await netcatty.createVaultBackup({payload})).created) return false
    const second=(await netcatty.listVaultBackups())[0]
    return JSON.stringify((await netcatty.readVaultBackup({id:second.id})).payload)===JSON.stringify(payload)
  }
  return true
}
const run = mode=>electron(`(${fixture})(${JSON.stringify(mode)},${JSON.stringify(values)})`,mode==='basic'?'basic':'gnome-libsecret')
function snapshot(root) {
  const files={}
  for(const path of fs.readdirSync(root,{recursive:true})) {
    const file=root+'/'+path
    const stat=fs.lstatSync(file)
    if(stat.isDirectory()) files[path+'/']=true
    if(!stat.isFile()) continue
    const bytes=fs.readFileSync(file)
    for(const marker of [...values,...backup,...extraMarkers,'BEGIN ENCRYPTED PRIVATE KEY',unlock]) {
      assert(!bytes.includes(marker) && !bytes.includes(Buffer.from(marker,'utf16le')),'cleartext detected')
    }
    files[path]=createHash('sha256').update(bytes).digest('hex')
  }
  return files
}
function readNative(stage) {
  execFileSync('/tmp/lab/read-native',[],{input:values.join('\0')})
  console.log(stage,'native API: five fields match')
}
async function launch(name, success=false, extra={}) {
  const before=snapshot(source)
  let importedKeyEnvelope
  const protectionFailure=name.startsWith('kwallet-') || (kde && name==='offline') || (candidate && ['locked','offline','unknown-owner','target-missing'].includes(name))
  if(protectionFailure) execFileSync('/tmp/lab/read-native',['--expect-protection-error'],{env:{...process.env,...extra},timeout:15000})
  assert(Object.keys(before).some(p=>p.startsWith('Local Storage/leveldb/')))
  if(success) bus('set-property','org.a11y.Bus','/org/a11y/bus','org.a11y.Status','IsEnabled','b','true')
  const app=spawn('/tmp/lab/gpui',[],{env:{...process.env,...extra},stdio:'ignore'})
  const exit=once(app,'exit')
  if(protectionFailure) {
    const window=spawnSync('timeout',['12','xdotool','search','--sync','--onlyvisible','--all','--pid',String(app.pid),'--name','Netcatty'],{encoding:'utf8'})
    assert.equal(window.status,0,name+' missing recovery window')
    const id=window.stdout.trim().split('\n')[0]
    const phrases=['original profile','kwallet','cannot enable import','previous version','secret service','restart','close']
    let missing
    for(let attempt=0;attempt<5;attempt++) {
      await delay(600)
      const image=execFileSync('import',['-window',id,'png:-'])
      const text=execFileSync('tesseract',['stdin','stdout'],{input:image,encoding:'utf8'}).replace(/\s+/g,' ').toLowerCase()
      assert(!/skip|overwrite/.test(text))
      missing=phrases.find(phrase=>!text.includes(phrase))
      if(!missing) break
    }
    assert(!missing,name+' missing '+missing)
    console.log(name,'recovery guidance visible')
    execFileSync('xdotool',['windowfocus',id,'key',name==='kwallet-unlocked'?'Return':'Escape'])
  }
  for(let i=0;i<100 && app.exitCode===null && !app.signalCode;i++) {
    await delay(300)
    if(fs.existsSync(native+'/vault.json')) {
      assert(success,name+' unexpectedly imported')
      await delay(2000)
      if(name==='retry') {
        const rows=JSON.parse(fs.readFileSync(native+'/vault.json')).localStorage
        const key=rows.netcatty_keys_v1[0]
        importedKeyEnvelope=key.privateKey
        const fields=[rows.netcatty_hosts_v1.find(h=>h.id==='jump').password,key.privateKey,key.passphrase,
          rows.netcatty_identities_v1[0].password,rows.netcatty_proxy_profiles_v1[0].config.password]
        console.log('before edit: inline native envelopes',fields.filter(v=>v?.startsWith('enc:gpui:v1:')).length)
        if(totpLab) assert(rows.netcatty_hosts_v1.filter(h=>h.totp?.uri.startsWith('enc:gpui:v1:')).length===2)
        if(!downgrade) readNative('before edit')
      }
      execFileSync('python3',['-B','/tmp/lab/edit.py',String(app.pid),name])
      break
    }
    if(!success && !protectionFailure) {
      const dialog=spawnSync('xdotool',['search','--onlyvisible','--all','--pid',String(app.pid),'--name','Netcatty'],{encoding:'utf8'})
      if(dialog.status===0) execFileSync('xdotool',['windowfocus',dialog.stdout.trim().split('\n')[0],'key','Escape'])
      else execFileSync('xdotool',['key','Escape'])
    }
  }
  const [code]=await exit
  assert.equal(code,success?0:1,name)
  assert.deepEqual(snapshot(source),before)
  if(success) {
    const rows=JSON.parse(fs.readFileSync(native+'/vault.json')).localStorage
    assert.deepEqual(rows.netcatty_hosts_v1.map(h=>h.id).sort(),['jump','service','target'])
    const jump=rows.netcatty_hosts_v1.find(h=>h.id==='jump')
    assert(jump.label==='Edited relay')
    const target=rows.netcatty_hosts_v1.find(h=>h.id==='target')
    const svc=rows.netcatty_hosts_v1.find(h=>h.id==='service')
    assert(target.identityFileId==='k' && target.hostChain.hostIds.join()==='jump')
    assert(svc.identityId==='i' && svc.proxyProfileId==='p')
    const key=rows.netcatty_keys_v1[0]
    const identity=rows.netcatty_identities_v1[0]
    const proxy=rows.netcatty_proxy_profiles_v1[0]
    assert(identity.username==='svc' && key.id==='k' && proxy.id==='p')
    if(!downgrade) readNative(name)
    assert(fs.existsSync(native+'/settings.json'))
  } else if(name==='target-missing') {
    assert.deepEqual(fs.readdirSync(native).sort(),['storage-key-id','storage-key.lock','vault.lock'])
  } else if(fs.existsSync(native)) assert(fs.readdirSync(native).every(f=>f==='vault.lock'))
  snapshot('.')
  console.log(name,code,'source unchanged; no cleartext markers')
  return importedKeyEnvelope
}
const backup=[]
const extraMarkers=[]
if(totpLab) {
  for(const id of ['target','service']) {
    const seed=Array.from(randomBytes(32),b=>'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567'[b&31]).join('')
    extraMarkers.push(seed)
    values.push(`otpauth://totp/Lab:${id}?secret=${seed}&issuer=Lab`)
  }
  assert(await run('totp-broken')===true)
  await launch('totp-broken')
  assert(await run('totp')===true && await run('totp-read')===true)
  const before=snapshot(source)
  for(const stage of ['retry','reopen']) {
    await launch(stage,true)
    const rows=JSON.parse(fs.readFileSync(native+'/vault.json')).localStorage.netcatty_hosts_v1
    assert(rows.filter(h=>h.gpuiHostTotpUri===true && h.totp?.uri==='').length===2)
    execFileSync('/tmp/lab/read-native',['--totp'],{input:values.join('\0'),stdio:['pipe','ignore','ignore']})
    console.log(stage,'two protected TOTP records, policies, references and five credentials match')
  }
  const output='Netcatty-Electron-Export', saved=snapshot(native)
  assert(spawnSync('/tmp/lab/gpui',['--export-electron-vault'],{stdio:'ignore',timeout:30000}).status===0)
  snapshot('.')
  for(const stage of ['first','cold']) {
    const app=spawn('/tmp/lab/opt/Netcatty/netcatty',['--remote-debugging-port=9333','--password-store=gnome-libsecret',`--user-data-dir=${process.cwd()}/${output}`],{stdio:'ignore'})
    assert(await evaluate(app,`(${fixture})('totp-read',${JSON.stringify(values)})`)===true)
    console.log(stage,'Electron protected TOTP records and references match')
  }
  assert.deepEqual(snapshot(source),before)
  assert.deepEqual(snapshot(native),saved)
  snapshot('.')
  process.exit(0)
}
if(lockedImport) {
  assert.equal(await run('valid'),true)
  const pass=secret(), wrong=secret()
  extraMarkers.push(pass,wrong)
  assert.equal(await electron(`(async()=>{
    await netcatty.requestAppLockPasswordChange({nextPassword:${JSON.stringify(pass)}})
    await netcatty.requestAppLockEnable()
    await netcatty.setAppLockTimeoutMinutes(5)
    await netcatty.setAppLockRuntimeLocked('manual')
    return (await netcatty.getAppLockRuntimeState()).locked
  })()`),true)
  bus('set-property','org.a11y.Bus','/org/a11y/bus','org.a11y.Status','IsEnabled','b','true')
  const before=snapshot(source)
  const {exercise}=await import('./locked-import.mjs')
  await exercise({pass,wrong,source,native,readNative,verify:()=>{
    assert.deepEqual(snapshot(source),before)
    snapshot('.')
  }})
  process.exit(0)
}
if(lockLab) {
  assert.equal(await run('valid'),true)
  await launch('retry',true)
  const original=secret(), local=secret()
  extraMarkers.push(original,local)
  async function gate(setup,pass,other) {
    if(setup) {
      await netcatty.requestAppLockPasswordChange({nextPassword:pass})
      await netcatty.requestAppLockEnable()
      await netcatty.setAppLockRuntimeLocked('manual')
    }
    const locked=async()=> (await netcatty.getAppLockRuntimeState()).locked
    const visible=()=>!!document.querySelector('[data-app-lock-overlay]')
    const wait=()=>new Promise(resolve=>setTimeout(resolve,500))
    await wait()
    if(!(await netcatty.getAppLockSettings()).enabled || !await locked() || !visible()) return 'gate missing'
    await netcatty.requestAppLockUnlock(other)
    await wait()
    if(!await locked() || !visible()) return 'wrong authorization'
    await netcatty.requestAppLockUnlock(pass)
    await wait()
    if(await locked() || visible()) return 'still locked'
    return JSON.parse(localStorage.getItem('netcatty_hosts_v1')).find(h=>h.id==='jump').label
  }
  const check=async setup=>assert.equal(await electron(`(${gate})(${setup},${JSON.stringify(original)},${JSON.stringify(local)})`),'jump')
  await check(true)
  const {pbkdf2Sync}=await import('node:crypto')
  const path=native+'/settings.json', settings=JSON.parse(fs.readFileSync(path))
  assert(!settings.settings.appLockEnabled && !settings.appLockVerifier)
  const salt=randomBytes(16), iterations=600000
  settings.settings.appLockEnabled=true
  settings.appLockVerifier={version:1,algorithm:'PBKDF2-SHA256',iterations,salt:salt.toString('base64'),hash:pbkdf2Sync(local,salt,iterations,32,'sha256').toString('base64')}
  fs.writeFileSync(path,JSON.stringify(settings))
  const refuse=()=>{
    const before=snapshot(native), old=snapshot(source)
    assert.equal(spawnSync('/tmp/lab/gpui',['--export-electron-vault'],{timeout:30000}).status,1)
    assert.deepEqual(snapshot(native),before)
    assert.deepEqual(snapshot(source),old)
    assert(!fs.readdirSync('.').some(n=>n==='Netcatty-Electron-Export'||n.startsWith('.netcatty-export-')))
  }
  refuse()
  for(const stage of ['first','cold']) {
    const app=spawn('/tmp/lab/gpui',[],{stdio:'ignore'})
    const exit=once(app,'exit')
    execFileSync('python3',['-B','/tmp/lab/edit.py',String(app.pid),'app-lock'],{input:original+'\n'+local+'\n',timeout:60000,stdio:['pipe','inherit','inherit']})
    assert.equal((await exit)[0],0)
    refuse()
    await check(false)
    console.log(stage,'both gates visible; cross-password rejected; own password accepted; GPUI edited, Electron original; export refused, no copy')
  }
  process.exit(0)
}
if(downgrade) {
  assert.equal(await run('valid'),true)
  const before=snapshot(source)
  const importedKeyEnvelope=await launch('retry',true)
  extraMarkers.push(secret(),secret(),secret())
  const edit=spawnSync('/tmp/lab/read-native',['linux_lab_downgrade','--ignored','--test-threads=1'],
    {input:extraMarkers.join('\0'),encoding:'utf8',timeout:60000})
  assert(edit.status===0 && edit.stdout.includes('1 passed'),'GPUI save and reopen failed')
  assert.deepEqual(snapshot(source),before)
  snapshot('.')
  console.log('GPUI reopened all three passwords; Electron source unchanged')
  const output='Netcatty-Electron-Export'
  const vaultPath=native+'/vault.json'
  const data=JSON.parse(fs.readFileSync(vaultPath))
  data.localStorage.netcatty_hosts_v1.find(h=>h.id==='added').futureField={label:'保留🔒'}
  const rules=data.localStorage.netcatty_port_forwarding_v1=['local','remote','dynamic'].map((type,i)=>({
    id:`manual-${i}`,label:`手动 ${type}`,type,hostId:['target','service','added'][i],order:3-i,
    bindAddress:'127.0.0.1',localPort:32001+i,createdAt:123+i,status:'inactive',autoStart:false,autoReconnect:false,
    ...(i===2?{}:{remoteHost:'db.invalid',remotePort:5401+i})
  }))
  fs.writeFileSync(vaultPath,JSON.stringify(data))
  const nativeBefore=snapshot(native)
  const cmd=['/tmp/lab/gpui','--export-electron-vault']
  const options={encoding:'utf8',timeout:30000}
  const unknown=structuredClone(data)
  unknown.localStorage.netcatty_future_v1=[{id:'only-copy'}]
  const broken=structuredClone(data)
  // Editing moves the key to a secret slot. Truncating its empty placeholder is a no-op.
  const key=broken.localStorage.netcatty_keys_v1[0]
  assert(key.gpuiKeyPrivateKey===true && key.privateKey==='')
  assert(importedKeyEnvelope.startsWith('enc:gpui:v1:') && importedKeyEnvelope.length>20)
  delete key.gpuiKeyPrivateKey
  key.privateKey=importedKeyEnvelope.slice(0,-8)
  const refused=[{autoStart:true},{autoReconnect:true},{autoStart:undefined},{autoReconnect:undefined},
    {hostId:'missing'},{id:'manual-1'},{futurePolicy:true},{remotePort:0}].map(change=>{
    const copy=structuredClone(data)
    Object.assign(copy.localStorage.netcatty_port_forwarding_v1[0],change)
    return copy
  })
  const running=['active','connecting','error'].map(status=>{
    const copy=structuredClone(data)
    copy.localStorage.netcatty_port_forwarding_v1[0].status=status
    return copy
  })
  for(const [i,input] of [unknown,broken,...refused,...running].entries()) {
    fs.writeFileSync(vaultPath,JSON.stringify(input))
    const unsupported=snapshot(native)
    assert.equal(spawnSync(cmd[0],cmd.slice(1),options).status,1,`export refusal case ${i}`)
    assert.deepEqual(snapshot(native),unsupported)
    assert(!fs.existsSync(output))
  }
  console.log('eight forwarding policy/reference failures and three non-inactive states refused')
  fs.writeFileSync(vaultPath,JSON.stringify(data))
  fs.symlinkSync(source,output)
  assert.equal(spawnSync(cmd[0],cmd.slice(1),options).status,1)
  assert.equal(fs.readlinkSync(output),source)
  assert.deepEqual(snapshot(source),before)
  fs.unlinkSync(output)
  const blocked=spawnSync(cmd[0],cmd.slice(1),{...options,env:{...process.env,DBUS_SESSION_BUS_ADDRESS:'unix:path=/run/lab/absent'}})
  assert.equal(blocked.status,1)
  assert(!fs.existsSync(output))
  const failed=spawnSync('strace',['-qq','-f','-e','trace=renameat2','-e','inject=renameat2:error=EIO:when=1',...cmd],options)
  assert(failed.status===1 && failed.stderr.includes('INJECTED'),'expected atomic publication failure: '+failed.stderr.slice(0,350))
  assert(!fs.existsSync(output) && !fs.readdirSync('.').some(n=>n.startsWith('.netcatty-export-')))
  assert.deepEqual(snapshot(native),nativeBefore)
  assert.deepEqual(snapshot(source),before)
  console.log('unknown collection, damaged key, linked target, unavailable keyring and rename EIO refused without partial publication')
  const race=spawn('strace',['-qq','-f','-e','trace=renameat2','-e','inject=renameat2:delay_enter=2s:when=1',...cmd],{stdio:'ignore'})
  const exit=once(race,'exit')
  while(race.exitCode===null && !fs.readdirSync('.').some(n=>n.startsWith('.netcatty-export-'))) await delay(10)
  fs.mkdirSync(output)
  const inode=fs.statSync(output).ino
  assert.equal((await exit)[0],1)
  assert.equal(fs.statSync(output).ino,inode)
  fs.rmdirSync(output)
  function checkPrivate(path) {
    const stat=fs.lstatSync(path)
    assert.equal(stat.uid,process.getuid())
    assert(stat.isDirectory() || stat.isFile())
    assert.equal(stat.mode & 0o777,stat.isDirectory()?0o700:0o600)
    if(stat.isDirectory()) for(const child of fs.readdirSync(path)) checkPrivate(`${path}/${child}`)
  }
  const interrupted=spawnSync('strace',['-qq','-f','-e','trace=renameat2','-e','inject=renameat2:signal=SIGKILL:error=EIO:when=1',...cmd],options)
  assert(interrupted.signal==='SIGKILL' && interrupted.stderr.includes('renameat2('),'missing publication interruption: '+interrupted.stderr.slice(0,300))
  const stages=fs.readdirSync('.').filter(name=>name.startsWith('.netcatty-export-'))
  assert.equal(stages.length,1)
  checkPrivate(stages[0])
  assert(fs.existsSync(stages[0]+'/Local Storage/leveldb/CURRENT'))
  assert(!fs.existsSync(output))
  assert.deepEqual(snapshot(native),nativeBefore)
  assert.deepEqual(snapshot(source),before)
  snapshot('.')
  console.log('offline and interrupted publication kept both profiles unchanged')
  const exported=spawnSync(cmd[0],cmd.slice(1),options)
  assert.equal(exported.status,0,exported.stderr)
  checkPrivate(output)
  console.log('late target preserved; interrupted and published trees private')
  const published=snapshot(output)
  assert.equal(spawnSync(cmd[0],cmd.slice(1),options).status,1)
  assert.deepEqual(snapshot(output),published)
  for(const stage of ['first open','cold reopen']) {
    const app=spawn('/tmp/lab/opt/Netcatty/netcatty',['--remote-debugging-port=9333','--password-store=gnome-libsecret',`--user-data-dir=${process.cwd()}/${output}`],{stdio:'ignore'})
    const result=await evaluate(app,`(${fixture})('downgrade',${JSON.stringify(values)},${JSON.stringify(extraMarkers)})`)
    assert.deepEqual(result,{passwords:['current','current','current'],rules,tunnels:[]})
    console.log(stage,'three passwords current; local, remote and dynamic rules identical; zero tunnels')
  }
  assert.deepEqual(snapshot(source),before)
  assert.deepEqual(snapshot(native),nativeBefore)
  snapshot('.')
  console.log('independent Electron vault verified; originals unchanged, overwrite refused, no cleartext markers')
  process.exit(0)
}
if(history) {
  const {verifyHistory}=await import('./history.mjs')
  await verifyHistory({electron,snapshot,source,native,bus,login,service,prop,unlockLogin,extraMarkers})
  process.exit(0)
}
if(swap || process.argv[2]==='candidate-revoke') {
  const pass=secret()
  backup.push(secret(),generateKeyPairSync('rsa',{modulusLength:2048,privateKeyEncoding:{type:'pkcs8',format:'pem',cipher:'aes-256-cbc',passphrase:pass}}).privateKey,pass,secret(),secret())
  const provider=fs.existsSync('/tmp/lab/provider-mode')?[secret(),secret(),secret()]:[]
  extraMarkers.push(...provider)
  const bridge=mode=>electron(`(${fixture})('${mode}',${JSON.stringify(values)},${JSON.stringify(backup)},${JSON.stringify(provider)})`)
  assert(await bridge('backup')===true,'bridge')
  const paths=Object.keys(snapshot(source)).filter(p=>p.startsWith('vault-backups/')&&p.endsWith('.json')).sort()
  assert.equal(paths.length,2)
  const [file,other]=paths
  fs.renameSync(source+'/'+other,'/home/lab/alternate')
  const before=snapshot(source)
  assert(file && JSON.parse(fs.readFileSync(source+'/'+file)).payloadEncoding==='safeStorage-gzip-v1')
  console.log('bridge created and read gzip backup')
  bus('set-property','org.a11y.Bus','/org/a11y/bus','org.a11y.Status','IsEnabled','b','true')
  const initial=spawn('/tmp/lab/gpui',[],{stdio:'ignore'})
  await delay(3000)
  readNative('current')
  initial.kill(); await once(initial,'exit')
  const settings=native+'/settings.json'
  const prefs=fs.existsSync(settings)?JSON.parse(fs.readFileSync(settings)):{settings:{},localStorage:{}}
  prefs.settings.ai={...prefs.settings.ai,globalPermissionMode:'observer',commandBlocklist:['blocked']}
  prefs.localStorage.netcatty_term_font_size_v1=23
  prefs.localStorage.netcatty_theme_v1='light'
  fs.writeFileSync(settings,JSON.stringify(prefs))
  function verifyPrefs(theme) {
    const {settings:s,localStorage:l}=JSON.parse(fs.readFileSync(settings))
    assert(s.ai.globalPermissionMode==='observer' && JSON.stringify(s.ai.commandBlocklist)==='["blocked"]')
    assert(l.netcatty_term_font_size_v1===23)
    if(theme==='light') assert(l.netcatty_theme_v1===theme)
    else {
      const raw=fs.readFileSync(native+'/vault.json','utf8')
      const p=JSON.parse(raw).payload.settings
      assert(p.theme==='dark' && p.noteFontSize===19 && p.terminalFontSize===23)
      assert(p.ai.globalPermissionMode==='observer' && JSON.stringify(p.ai.commandBlocklist)==='["blocked"]')
      console.log('projection verified')
    }
  }
  const interrupt=fs.existsSync('/tmp/lab/exit-app')
  if(fs.existsSync('/tmp/lab/slot') || fs.existsSync('/tmp/lab/slot-before')) {
    const {verifySlot}=await import('./slot.mjs')
    await verifySlot({native,snapshot,source,before,readNative,extraMarkers})
    assert(await bridge('read')===true,'Electron original host and credentials')
    assert(await bridge('read-backup')===true,'Electron rollback')
    console.log('slot Electron readback matched')
    process.exit(0)
  }
  let app=interrupt ? spawn('/tmp/lab/exit-app',[],{stdio:'ignore',env:{...process.env,NC_LAB_EXIT_AFTER_RESTORE:'1'}}) : spawn('/tmp/lab/gpui',[],{stdio:'ignore'})
  await delay(4000)
  const retention=native+'/local-vault-backup-max-count'
  fs.writeFileSync(retention,'1')
  const master=randomBytes(14).toString('hex')
  extraMarkers.push(master)
  const {createInterface}=await import('node:readline')
  let driver,output
  function attach(pid,mode) {
    driver=spawn('python3',['-B','/tmp/lab/edit.py',String(pid),mode],{stdio:['pipe','pipe','inherit']})
    driver.stdin.write(master+'\n')
    output=createInterface({input:driver.stdout})[Symbol.asyncIterator]()
  }
  attach(app.pid,'restore')
  async function step(cmd,expected) {
    if(cmd) driver.stdin.write(cmd+'\n')
    let line
    do { line=(await output.next()).value; assert(line,'driver ended') } while(!line.startsWith('OCR'))
    if(expected && !expected.test(line)) {console.log('screen',line);assert.fail('screen mismatch')}
    return line
  }
  async function openHistory() {
    await step()
    await step('105,414 748,348',/Master/)
    await step('625,246 type 625,354 type')
    await step('625,246 ctrl+a type 625,354 ctrl+a type 580,412 750,485')
    await delay(9000)
    await step('Tab',/Status/)
    return step('1000,175 scroll scroll scroll',/History/)
  }
  const row=await openHistory()
  const click='1174,'+(Number(row.match(/Electron:\d+,(\d+)/)[1])+6)
  const target=snapshot(native)
  verifyPrefs('light')
  const key='credentials/e48392b67a909c18161e4050c31b9c46d717df72fd8f2297888deb4863e3201e'
  assert(!target[key] && !Object.keys(target).some(p=>p.endsWith('-before_restore.json')))
  console.log('fresh without backup key',process.argv[2])
  const same=()=>{
    const after=snapshot(native)
    const changed=[...new Set([...Object.keys(after),...Object.keys(target)])].filter(k=>target[k]!==after[k])
    console.log('changed',JSON.stringify(changed))
    assert.deepEqual(snapshot(source),before);readNative('unchanged')
    assert.equal(changed.length,0,'target changed after cancellation or rejection')
  }
  await step(click,/Cancel/)
  await step('Escape',/Electron/)
  same()
  const item=prop(login,'Collection','Items').split('"').find(p=>p.startsWith(login+'/') && prop(p,'Item','Attributes').includes('"application" "netcatty"'))
  assert(item)
  const change=owner=>bus('set-property',service,item,'org.freedesktop.Secret.Item','Attributes','a{ss}','2','application',owner,'xdg:schema','chrome_libsecret_os_crypt_password_v2')
  await step(click,/Cancel/)
  async function reject() {
    if(swap) {
      await step('swap Tab Return',/Electron/)
      await step('undo',/Electron/)
    } else {
      change('other-lab-app')
      await step('Tab Return',/Electron/)
      change('netcatty')
    }
  }
  await reject()
  same()
  await step(click,/Cancel/)
  if(interrupt) {
    const exits=Promise.all([once(app,'exit'),once(driver,'exit')])
    driver.stdin.end('Tab Return finish\n')
    const [[code],[driverCode]]=await exits
    assert(code===73 && driverCode===0,'missing post-commit exit')
    console.log('existing restore committed before UI receipt')
  } else await step('Tab Return')
  await delay(1800)
  const protection=()=>Object.entries(snapshot(native)).filter(([p])=>/^backups\/.*-before_restore\.json$/.test(p))
  const copies=protection()
  assert.equal(copies.length,1)
  assert(!target[copies[0][0]])
  const restored=()=>{
    verifyPrefs('dark')
    execFileSync('/tmp/lab/read-native',[],{input:backup.join('\0')})
    assert.deepEqual(snapshot(source),before)
    assert.equal(fs.readFileSync(retention,'utf8'),'1')
    assert.equal(snapshot(native)[copies[0][0]],copies[0][1],'lost original protection copy')
    snapshot('.')
  }
  restored()
  console.log('restored five fields')
  if(interrupt) {
    app=spawn('/tmp/lab/gpui',[],{stdio:'ignore'})
    await delay(4000)
    restored()
    attach(app.pid,'rebind')
  }
  const mixed=interrupt ? await openHistory() : await step('Tab',/Electron/)
  const y=Number(mixed.match(/Electron:\d+,(\d+)/)[1])
  if(!interrupt) assert(y>Number(row.match(/Electron:\d+,(\d+)/)[1])+30,'Electron row did not move below protection copy')
  const savedTarget=snapshot(native)
  assert(savedTarget[key])
  await step('1174,'+(y+6),/Cancel/)
  await reject()
  assert.deepEqual(snapshot(native),savedTarget)
  console.log('existing key and target unchanged')
  restored()
  const priorPayload=JSON.parse(fs.readFileSync(native+'/vault.json')).payload
  await step('1174,'+(y+6),/Cancel/)
  await step('Tab Return',/Electron/)
  await delay(1800)
  console.log('repeat protection count',protection().length)
  assert(isDeepStrictEqual(priorPayload,JSON.parse(fs.readFileSync(native+'/vault.json')).payload),'repeat changed payload')
  console.log('repeat identical payload')
  assert.equal(protection().length,2)
  restored()
  driver.stdin.end('\n')
  assert.equal(await new Promise(resolve=>driver.once('exit',resolve)),0)
  app.kill(); await new Promise(resolve=>app.once('exit',resolve))
  const cold=spawn('/tmp/lab/gpui',[],{stdio:'ignore'})
  await delay(4000)
  assert(cold.exitCode===null)
  restored()
  console.log('cold five fields; source unchanged; no markers')
  if(fs.existsSync('/tmp/lab/read-prefs')) {
    const result=spawnSync('/tmp/lab/read-prefs',['linux_restored_settings_reader','--ignored','--test-threads=1'],{input:provider.join('\0'),encoding:'utf8'})
    assert(result.status===0 && result.stdout.includes('1 passed; 0 failed'),'settings runtime read failed')
    console.log('preferences runtime verified')
  }
  const sourcePath=source+'/'+file
  const original=fs.readFileSync(sourcePath)
  if(provider.length) {
    const {id,createdAt}=JSON.parse(original)
    fs.writeFileSync(sourcePath,JSON.stringify({...JSON.parse(fs.readFileSync('alternate')),id,createdAt}))
  }
  attach(cold.pid,provider.length?'rebind':'rollback')
  const history=await openHistory()
  const index=protection().sort().reverse().findIndex(([p])=>p===copies[0][0])
  assert.equal(index,1)
  const top=Number(history.match(/History:\d+,(\d+)/)[1])
  const current=snapshot(native)
  const selected=snapshot(source)
  await step('1174,'+(top+76+68*(provider.length?2:index)),/Cancel/)
  await step('Tab Return')
  await delay(1800)
  if(provider.length) {
    assert.deepEqual(snapshot(source),selected)
    assert.deepEqual(snapshot(native),current)
    fs.writeFileSync(sourcePath,original)
    restored()
    console.log('existing provider binding unchanged')
  } else readNative('rollback')
  driver.stdin.end('\n')
  assert.equal(await new Promise(resolve=>driver.once('exit',resolve)),0)
  assert.deepEqual(snapshot(source),before)
  cold.kill(); await once(cold,'exit')
  assert(await bridge('read-backup')===true,'Electron backup readback')
  console.log('preferences Electron backup verified')
  snapshot('.')
  process.exit(0)
}
if(kde) {
  const {testWallet}=await import('./wallet.mjs')
  const compat=mode=>forced(`(${fixture})(${JSON.stringify(mode)},${JSON.stringify(values)})`,'gnome-libsecret')
  await testWallet({run,launch,source,bus,compat,password:unlock})
  process.exit(0)
}
for(const mode of ['basic','v10-placeholder','missing','broken','valid']) {
  if(fs.existsSync(source)) fs.renameSync(source,`previous-${mode}`)
  const result=await run(mode)
  if(mode==='basic' && result==='unprotected') {
    console.log('basic: Electron returned unprotected input; refused to persist')
    continue
  }
  assert(result===true,mode)
  if(mode!=='valid') await launch(mode)
}
const items=prop(login,'Collection','Items').split('"').filter(p=>p.startsWith(login+'/'))
const matching=items.filter(p=>{
  const attrs=prop(p,'Item','Attributes')
  return attrs.includes('"application" "netcatty"') && attrs.includes('"xdg:schema" "chrome_libsecret_os_crypt_password_v2"')
})
assert.equal(matching.length,1)
console.log('GNOME Keyring v11 application=netcatty')
if(candidate) {
  const setOwner=owner=>bus('set-property',service,matching[0],'org.freedesktop.Secret.Item','Attributes',
    'a{ss}','2','application',owner,'xdg:schema','chrome_libsecret_os_crypt_password_v2')
  setOwner('other-lab-app')
  await launch('unknown-owner')
  setOwner('netcatty')
}
const lock=source+'/app-lock-settings.json'
fs.writeFileSync(lock,'{"enabled":true}',{flag:'wx'})
await launch('app-lock')
fs.unlinkSync(lock)
await launch('offline',false,{DBUS_SESSION_BUS_ADDRESS:'unix:path=/run/lab/absent'})
bus('call',service,'/org/freedesktop/secrets','org.freedesktop.Secret.Service','Lock','ao','1',login)
assert(prop(login,'Collection','Locked')==='b true')
await launch('locked')
assert(prop(login,'Collection','Locked')==='b true')
const lockedFiles=retryOnly && snapshot(native)
const owner=()=>bus('call','org.freedesktop.DBus','/org/freedesktop/DBus','org.freedesktop.DBus','NameHasOwner','s',service)
const pid=bus('call','org.freedesktop.DBus','/org/freedesktop/DBus','org.freedesktop.DBus','GetConnectionUnixProcessID','s',service).split(' ')[1]
assert(fs.readlinkSync(`/proc/${pid}/exe`)==='/usr/bin/gnome-keyring-daemon')
process.kill(Number(pid),'SIGTERM')
for(let i=0;i<50 && owner()==='b true';i++) await delay(100)
assert(owner()==='b false')
unlockLogin()
assert(prop(login,'Collection','Locked')==='b false')
if(candidate && !retryOnly) {
  const marker=native+'/storage-key-id'
  const id=crypto.randomUUID()
  fs.writeFileSync(marker,id,{flag:'wx'})
  await launch('target-missing')
  assert(fs.readFileSync(marker,'utf8')===id)
  fs.unlinkSync(marker)
}
if(retryOnly) assert.deepEqual(snapshot(native),lockedFiles)
await launch('retry',candidate)
if(candidate) await launch('restart',true)
const saved=candidate && snapshot(native)
assert(await run('read')===true,'Electron rollback')
if(candidate) {
  assert.deepEqual(snapshot(native),saved)
  readNative('after Electron rollback')
}
snapshot('.')
console.log('Electron cold read: original label and five fields match')
