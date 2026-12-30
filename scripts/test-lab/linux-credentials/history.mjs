import assert from 'node:assert/strict'
import fs from 'node:fs'
import {spawn,execFileSync} from 'node:child_process'
import {once} from 'node:events'
import {setTimeout as delay} from 'node:timers/promises'
import {isDeepStrictEqual as same} from 'node:util'
import {createInterface} from 'node:readline'
import {randomBytes} from 'node:crypto'

const mode=process.argv[2]
const empty=['history-empty','history-before'].includes(mode)
const rejected=['history-before','history-lost','history-locked'].includes(mode)

async function renderer(seed,password,replacement) {
  const extra={nested:['甲',false,0,null,{unicode:'🦊'}]}
  const host={id:'jump',label:'jump',hostname:'jump.invalid',username:'lab',port:22,protocol:'ssh',tags:[],os:'linux'}
  if(seed && password) {
    host.password=await netcatty.credentialsEncrypt(password)
    if(!host.password.startsWith('enc:v1:'))throw Error('missing test keyring')
    host.authMethod='password'
    host.savePassword=true
  }
  const log={id:'log1',hostId:'jump',hostLabel:'jump',hostname:host.hostname,username:'lab',protocol:'ssh',startTime:1700000000000,endTime:1700000010000,localUsername:'lab',localHostname:'test',saved:true,extra}
  const records={hosts:[host],notes:[{id:'note',title:'Note',content:'正文\r\n🦊',createdAt:1,updatedAt:2,linkedHostIds:['jump']}],
    snippets:[{id:'cmd',label:'cmd',command:'echo 保留',extra}],connection_logs:[log],
    shell_history:[{id:'sh',sessionId:'term',hostId:'jump',hostLabel:'jump',timestamp:1700000000000,command:'echo 独立',extra}],
    known_hosts:[{id:'known',hostname:'jump.invalid',port:22,keyType:'ssh-ed25519',publicKey:'fixture',discoveredAt:1,extra}]}
  const chat={id:'chat1',scope:{type:'global'},agentId:'catty',title:'IDB chat',createdAt:1,updatedAt:2,extra,
    messages:[{id:'m1',role:'user',content:'聊天 🦊',timestamp:2,extra}]}
  const stores={netcatty_ai_sessions:{sessions:chat,meta:{key:'migrationCompleted',value:true}},
    netcatty_connection_log_terminal_data:{entries:{id:log.id,data:'\x1b[31m回放🦊\x1b[0m\r\n',updatedAt:2}},
    netcatty_sync_blobs:{blobs:{key:'netcatty_sync_snapshots_v1',value:'[]'}}}
  const request=r=>new Promise((ok,fail)=>{r.onsuccess=()=>ok(r.result);r.onerror=()=>fail(r.error)})
  const result={}
  for(const [name,rows] of Object.entries(records)) {
    const key=`netcatty_${name}_v1`
    if(seed)localStorage.setItem(key,JSON.stringify(rows))
    // Electron can add starter snippets and defaults on a separate startup task.
    result[name]=JSON.parse(localStorage.getItem(key)).filter(r=>r.id===rows[0].id)
  }
  for(const [name,tables] of Object.entries(stores)) {
    const open=indexedDB.open(name)
    open.onupgradeneeded=()=>{for(const [table,row] of Object.entries(tables))open.result.createObjectStore(table,{keyPath:row.id?'id':'key'})}
    const db=await request(open)
    for(const [table,row] of Object.entries(tables)) {
      if(seed)await request(db.transaction(table,'readwrite').objectStore(table).put(row))
      result[table]=await request(db.transaction(table).objectStore(table).get(row.id??row.key))
    }
    db.close()
  }
  if(seed) {
    localStorage.setItem('netcatty_theme_v1',JSON.stringify('light'))
    const payload={hosts:[{...host,label:'Restored relay',...(replacement?{password:replacement}:{})}],keys:[],identities:[],proxyProfiles:[],groupConfigs:[],customGroups:[],portForwardingRules:[],
      notes:[{...records.notes[0],title:'Recovered note',extra}],snippets:[{...records.snippets[0],label:'Recovered snippet'}],
      aiSessions:[{...chat,title:'Recovered chat'}],syncedAt:Date.now()}
    if(!(await netcatty.createVaultBackup({payload})).created)throw Error('backup')
    const [item]=await netcatty.listVaultBackups()
    if(JSON.stringify((await netcatty.readVaultBackup({id:item.id})).payload)!==JSON.stringify(payload))throw Error('backup read')
  }
  return result
}

const master=randomBytes(14).toString('hex')
async function restore(app,prepare) {
  process.env.OMP_THREAD_LIMIT='1'
  const driver=spawn('python3',['-B','/tmp/lab/edit.py',String(app.pid),prepare?'history':'history-copy'],{stdio:['pipe','pipe','inherit']})
  const done=once(driver,'exit')
  const lines=createInterface({input:driver.stdout})[Symbol.asyncIterator]()
  driver.stdin.write(master+'\n')
  async function step(cmd,pattern) {
    if(cmd)driver.stdin.write(cmd+'\n')
    const {value}=await lines.next()
    assert.match(value,pattern)
    return value
  }
  await step('',/OCR/)
  await step('105,414',/Cloud/)
  await step('748,348',/Master/)
  await step('625,246 type 625,354 type',/OCR/)
  await step('625,246 ctrl+a type 625,354 ctrl+a type 580,412 750,485',/OCR/)
  await delay(9000)
  let status=await step('Tab',/OCR/)
  for(let i=0;i<5 && !/Status/.test(status);i++)status=await step('Shift_L',/OCR/)
  assert.match(status,/Status/)
  const row=await step('1000,175 scroll scroll scroll',/Electron/)
  const y=prepare?Number(row.match(/Electron:\d+,(\d+)/)[1])+6:Number(row.match(/History:\d+,(\d+)/)[1])+76
  await step('1174,'+y,/Cancel/)
  const verify=prepare?.()
  await step('Tab Return',/OCR/)
  const text=execFileSync('bash',['-c','convert x:$(xdotool getwindowfocus) -colorspace gray -resize 150% png:- | tesseract stdin stdout --psm 11 2>/dev/null'],{encoding:'utf8'})
  console.log('notice',/restore failed/i.test(text)?'failed':/restored|restore complete/i.test(text)?'success':'unconfirmed')
  await delay(2500)
  await verify?.()
  driver.stdin.end('finish\n')
  assert.equal((await done)[0],0)
  app.kill()
}

export async function verifyHistory({electron,snapshot,source,native,bus,login,service,prop,unlockLogin,extraMarkers}) {
  if(!empty)extraMarkers.push(crypto.randomUUID(),crypto.randomUUID())
  const read=seed=>electron(`(${renderer})(${seed},...${JSON.stringify(seed?extraMarkers:[])})`)
  const original=await read(true)
  assert(original?.sessions && original.entries && original.blobs)
  fs.cpSync(source,'control',{recursive:true})
  const control=await read(false)
  fs.renameSync(source,'reread-control')
  fs.renameSync('control',source)
  const before=snapshot(source)
  bus('set-property','org.a11y.Bus','/org/a11y/bus','org.a11y.Status','IsEnabled','b','true')
  function check(stage,label) {
    const rows=JSON.parse(fs.readFileSync(native+'/vault.json')).localStorage
    const fields={}
    const restored=stage.startsWith('restore')
    assert(!rows.netcatty_known_hosts_v1?.some(r=>r.id==='known'))
    for(const key of ['hosts','notes','snippets','connection_logs','shell_history']) {
      const row=rows[`netcatty_${key}_v1`]?.find(r=>r.id===original[key][0].id)
      const expected={...original[key][0]}
      if(key==='hosts'){expected.label=label;delete expected.password}
      if(key==='connection_logs')expected.terminalData=original.entries.data
      if(restored && key==='notes')Object.assign(expected,{title:'Recovered note',extra:original.sessions.extra})
      if(restored && key==='snippets')expected.label='Recovered snippet'
      fields[key]=Object.keys(expected).filter(k=>!same(row?.[k],expected[k]))
    }
    const chat={...original.sessions}
    if(restored)chat.title='Recovered chat'
    fields.chat=same(rows.netcatty_ai_sessions_v1?.find(r=>r.id===chat.id),chat)
    console.log(stage,JSON.stringify(fields))
    assert(fields.chat && Object.values(fields).every(v=>v===true || v.length===0),stage)
    assert.deepEqual(snapshot(source),before)
  }
  for(const stage of ['retry','restart']) {
    const app=spawn('/tmp/lab/gpui',[],{stdio:'ignore'})
    const exit=once(app,'exit')
    for(let i=0;i<70&&!fs.existsSync(native+'/vault.json');i++){await delay(300);execFileSync('xdotool',['key','Escape'])}
    await delay(2500)
    if(stage==='retry')check('import','jump')
    execFileSync('python3',['-B','/tmp/lab/edit.py',String(app.pid),stage],{timeout:30000})
    assert.equal((await exit)[0],0)
    check(stage,'Edited relay')
  }
  const app=spawn('/tmp/lab/gpui',[],{stdio:'ignore'})
  const exit=once(app,'exit')
  await delay(4000)
  let copy
  await restore(app,()=>{
    const target=snapshot(native)
    const markers=['storage-key-id','storage-key.lock','credentials/']
    console.log('before',mode,markers.map(k=>!!target[k]))
    assert(markers.every(k=>!!target[k]===!empty))
    const copies=s=>Object.keys(s).filter(k=>k.endsWith('-before_restore.json'))
    assert.equal(copies(target).length,0)
    let recover=async()=>{}
    if(mode==='history-lost') {
      const id=fs.readFileSync(native+'/storage-key-id','utf8')
      const item=prop(login,'Collection','Items').split('"').find(p=>p.startsWith(login+'/') && prop(p,'Item','Attributes').includes(id))
      assert(item)
      const attrs=JSON.parse(bus('--json=short','get-property',service,item,'org.freedesktop.Secret.Item','Attributes')).data
      const set=values=>bus('set-property',service,item,'org.freedesktop.Secret.Item','Attributes','a{ss}',String(Object.keys(values).length),...Object.entries(values).flat())
      set({application:'hidden-lab-key'})
      assert(!prop(item,'Item','Attributes').includes(id))
      recover=async()=>set(attrs)
    }
    if(mode==='history-locked') {
      bus('call',service,'/org/freedesktop/secrets','org.freedesktop.Secret.Service','Lock','ao','1',login)
      assert.equal(prop(login,'Collection','Locked'),'b true')
      recover=async()=>{
        assert.equal(prop(login,'Collection','Locked'),'b true')
        const pid=bus('call','org.freedesktop.DBus','/org/freedesktop/DBus','org.freedesktop.DBus','GetConnectionUnixProcessID','s',service).split(' ')[1]
        assert(fs.readlinkSync(`/proc/${pid}/exe`)==='/usr/bin/gnome-keyring-daemon')
        process.kill(Number(pid),'SIGTERM')
        await delay(1000)
        unlockLogin()
        assert.equal(prop(login,'Collection','Locked'),'b false')
      }
    }
    return async()=>{
      const after=snapshot(native)
      console.log('after',markers.map(k=>!!after[k]),'copies',copies(after).length,'unchanged',same(target,after))
      if(rejected)assert(same(target,after),'rejected write')
      else {
        assert.equal(copies(after).length,1)
        const path=copies(after)[0]
        copy=[path,after[path]]
        assert(!fs.readFileSync(native+'/'+path).includes('Edited relay'))
        assert(after['storage-key-id'] && after['credentials/'])
      }
      await recover()
    }
  })
  await exit
  const label=rejected?'Edited relay':'Restored relay'
  check(rejected?'rejected':'restore',label)
  const cold=spawn('/tmp/lab/gpui',[],{stdio:'ignore'})
  const closed=once(cold,'exit')
  await delay(3500)
  execFileSync('python3',['-B','/tmp/lab/edit.py',String(cold.pid),rejected?'restart':'restored'],{timeout:30000})
  assert.equal((await closed)[0],0)
  check(rejected?'rejected-cold':'restored-cold',label)
  if(copy) {
    assert.equal(snapshot(native)[copy[0]],copy[1])
    const rollback=spawn('/tmp/lab/gpui',[],{stdio:'ignore'})
    const rolled=once(rollback,'exit')
    await delay(4000)
    await restore(rollback)
    await rolled
    check('rollback','Edited relay')
  }
  snapshot('.')
  const reread=await read(false)
  for(const k of Object.keys(original)) {
    if(!Array.isArray(original[k]))assert(same(control[k],reread[k]),k)
    else {
      assert(control[k].length===1 && reread[k].length===1,k)
      for(const field of Object.keys(original[k][0]))assert(same(control[k][0][field],reread[k][0][field]),`${k}.${field}`)
    }
  }
  for(const k of ['sessions','entries','blobs','shell_history','connection_logs'])assert(same(original[k],reread[k]),k)
  assert(reread.notes.find(n=>n.id==='note')?.content===original.notes[0].content,'note content')
  assert(reread.snippets.find(s=>s.id==='cmd')?.command===original.snippets[0].command,'snippet command')
  const host=reread.hosts.find(h=>h.id==='jump')
  assert(host?.label==='jump' && host.password===original.hosts[0].password,'source host')
  console.log('control matched')
}
