import assert from 'node:assert/strict'
import {spawn,spawnSync,execFileSync} from 'node:child_process'
import {once} from 'node:events'
import {randomBytes} from 'node:crypto'
import fs from 'node:fs'
import {createInterface} from 'node:readline'
import {setTimeout as delay} from 'node:timers/promises'
import {isDeepStrictEqual as same} from 'node:util'

export async function verifySlot({native,snapshot,source,before,readNative,extraMarkers}) {
  const otherBefore=fs.existsSync('/tmp/lab/slot-other-before')
  const other=otherBefore || fs.existsSync('/tmp/lab/slot-other')
  const baseline=otherBefore || fs.existsSync('/tmp/lab/slot-before')
  const key='credentials/e48392b67a909c18161e4050c31b9c46d717df72fd8f2297888deb4863e3201e'
  const stamp='local-vault-backup-last-app-version'
  const master=randomBytes(14).toString('hex')
  extraMarkers.push(master)
  process.env.OMP_THREAD_LIMIT='1'
  const state=()=>snapshot(native)
  const copies=s=>Object.keys(s).filter(p=>p.startsWith('backups/') && p.endsWith('.json'))
  function manual() {
    const r=spawnSync('/tmp/lab/read-prefs',['linux_lab_manual_backup','--ignored','--test-threads=1'],{encoding:'utf8',timeout:30000})
    assert(r.stdout.includes('running 1 test'))
    assert(r.status===0 || (r.status===101 && r.stdout.includes('1 failed')))
    return r.status===0
  }
  fs.writeFileSync(native+'/local-vault-backup-max-count','1')
  assert(!state()[key] && !copies(state()).length)
  // Fork before either profile has a backup. Both use the same test device.
  if(other)fs.cpSync(native,'sibling',{recursive:true})
  assert(manual())
  // Make the current payload distinct so the retry cannot deduplicate it.
  await run(pid=>execFileSync('python3',['-B','/tmp/lab/edit.py',String(pid),'retry'],{timeout:30000}))
  const label=()=>JSON.parse(fs.readFileSync(native+'/vault.json')).localStorage.netcatty_hosts_v1.find(h=>h.id==='jump').label
  assert.equal(label(),'Edited relay')
  const original=state(), [old]=copies(original)
  assert(original[key] && original[stamp] && original['storage-key-id'] && copies(original).length===1)
  fs.renameSync(native+'/'+key,'saved-slot')
  if(other) {
    fs.renameSync(native,'primary')
    fs.renameSync('sibling',native)
    assert(manual())
    const sibling=state()
    assert(sibling[key] && sibling[key]!==original[key] && sibling['storage-key-id']===original['storage-key-id'])
    fs.renameSync(native,'sibling')
    fs.renameSync('primary',native)
    fs.copyFileSync('sibling/'+key,native+'/'+key)
    readNative('slot sibling installed, device intact')
  }
  const missing=state()
  assert(same({...missing,[key]:original[key]},original))
  fs.cpSync(native,'missing',{recursive:true})
  function reset(name,repair=false) {
    fs.renameSync(native,name)
    fs.cpSync('missing',native,{recursive:true})
    if(repair)fs.copyFileSync('saved-slot',native+'/'+key)
    assert(same(state(),repair?original:missing))
  }
  function report(stage,prior,success) {
    const after=state()
    console.log('slot',stage,JSON.stringify({slot:!!after[key],oldKept:after[old]===original[old],stampChanged:after[stamp]!==prior[stamp],unchanged:same(prior,after),count:copies(after).length,version:copies(after).some(p=>p.includes('app_version_change')),creds:same(Object.entries(prior).filter(([k])=>k.startsWith('credentials/')),Object.entries(after).filter(([k])=>k.startsWith('credentials/')))}))
    assert(after['storage-key-id']===original['storage-key-id'])
    assert(same(snapshot(source),before))
    if(success)assert(after[key] && (stage==='provider restore'?copies(after).length===2:!after[old] && copies(after).length===1))
    else assert(same(prior,after),stage)
  }
  const inPlace=other && !baseline
  const primaryRoot=fs.statSync(native).ino
  const ok=manual()
  console.log('slot manual result',ok,'vault unchanged',state()['vault.json']===missing['vault.json'])
  report('manual probe',missing,baseline)
  assert.equal(ok,baseline)
  if(inPlace)readNative('slot manual rejected')
  else reset('manual-result')
  async function run(action) {
    const app=spawn('/tmp/lab/gpui',[],{stdio:'ignore'})
    const exit=once(app,'exit')
    await delay(4500)
    assert(app.exitCode===null)
    if(action)await action(app.pid)
    if(app.exitCode===null)app.kill()
    await exit
  }
  if(baseline)for(const repair of [false,true]) {
    fs.writeFileSync(native+'/'+stamp,'0.0.0-lab-previous')
    const prior=state()
    await run()
    console.log('slot version vault unchanged',state()['vault.json']===prior['vault.json'])
    report(repair?'version retry':other?'version other':'version missing',prior,repair||baseline)
    assert.equal(state()[stamp]===original[stamp],repair||baseline)
    reset(repair?'version-ok':'version-result',!repair)
  }
  let confirmed
  async function restore(pid,rollback,version,unreadable=false) {
    const driver=spawn('python3',['-B','/tmp/lab/edit.py',String(pid),version?'history-version':'history'],{stdio:['pipe','pipe','inherit']})
    const done=once(driver,'exit')
    const lines=createInterface({input:driver.stdout})[Symbol.asyncIterator]()
    driver.stdin.write(master+'\n')
    async function step(cmd,re=/OCR/) {
      if(cmd)driver.stdin.write(cmd+'\n')
      const {value}=await lines.next()
      assert.match(value,re)
      return value
    }
    await step('')
    await step('105,414 748,348',/Master/)
    await step('625,246 type 625,354 type')
    await step('625,246 ctrl+a type 625,354 ctrl+a type 580,412 750,485')
    await delay(10000)
    await step('Tab',/Status/)
    const row=await step('1000,175 scroll scroll scroll',/History/)
    const y=rollback?Number(row.match(/History:\d+,(\d+)/)[1])+76:Number(row.match(/Electron:\d+,(\d+)/)[1])+6
    await step('1174,'+y,/Cancel/)
    const prior=state()
    if(version)assert(copies(prior).length===1 && prior[version.path]===version.digest)
    if(!rollback) {
      confirmed=prior
      const changed=[...new Set([...Object.keys(prior),...Object.keys(missing)])].filter(k=>prior[k]!==missing[k])
      console.log('slot setup changes',JSON.stringify(changed.map(k=>k.split('/')[0])))
      assert(prior[key]===missing[key] && prior[old]===original[old] && prior[stamp]===original[stamp])
    }
    await step('Tab Return',/Electron/)
    await delay(2500)
    if(unreadable)report('old native read rejected',prior,false)
    if(!rollback) {
      console.log('slot provider vault unchanged',state()['vault.json']===prior['vault.json'],'label',label())
      report('provider restore',prior,baseline)
    }
    driver.stdin.end('finish\n')
    assert.equal((await done)[0],0)
  }
  if(other) {
    await run(pid=>restore(pid,true,undefined,true))
    assert.equal(label(),'Edited relay')
    if(!inPlace)reset('unreadable-result')
  }
  await run(pid=>restore(pid,false))
  if(!baseline) {
    assert(same(state(),confirmed),'provider directory changed after exit')
    await run()
    assert.equal(label(),'Edited relay')
    assert(same(state(),confirmed),'provider directory changed on restart')
    readNative('slot provider rejected')
  }
  if(inPlace) {
    assert.equal(fs.statSync(native).ino,primaryRoot)
    assert(confirmed[old]===original[old] && confirmed[key]===missing[key])
    fs.copyFileSync('saved-slot',native+'/'+key)
    assert(same(state(),{...confirmed,[key]:original[key]}))
    console.log('slot original restored in place, old ciphertext',original[old].slice(0,12))
  } else reset('provider-result',true)
  assert.equal(label(),'Edited relay')
  await run(pid=>restore(pid,true))
  assert.equal(label(),'jump')
  await run()
  assert.equal(label(),'jump')
  readNative('slot cold rollback')
  if(inPlace)assert.equal(fs.statSync(native).ino,primaryRoot)
  if(!baseline) {
    reset('old-rollback-result')
    fs.writeFileSync(native+'/'+stamp,'0.0.0-lab-previous')
    const prior=state()
    const root=fs.statSync(native).ino
    const cold=()=>run(pid=>execFileSync('python3',['-B','/tmp/lab/edit.py',String(pid),'restart'],{timeout:30000}))
    for(const attempt of [1,2]) {
      await cold()
      report(`${other?'other':'missing'} cold ${attempt}`,prior,false)
      readNative(`slot rejected cold ${attempt}`)
    }
    fs.renameSync('saved-slot',native+'/'+key)
    assert(same(state(),{...prior,[key]:original[key]}))
    await cold()
    report('in-place retry',prior,true)
    const saved=state(), [path]=copies(saved)
    assert(path.includes('app_version_change') && saved[stamp]===original[stamp] && saved[key]===original[key])
    assert.equal(fs.readFileSync(native+'/local-vault-backup-max-count','utf8'),'1')
    await cold()
    assert(same(state(),saved),'duplicate backup after retry')
    assert.equal(fs.statSync(native).ino,root)
    console.log('slot same directory, single version backup, no repeat',saved[path].slice(0,12))
    await run(pid=>execFileSync('python3',['-B','/tmp/lab/edit.py',String(pid),'after-retry'],{timeout:30000}))
    assert.equal(label(),'After retry')
    await run(pid=>restore(pid,true,{path,digest:saved[path]}))
    assert.equal(label(),'Edited relay')
    await cold()
    assert.equal(label(),'Edited relay')
    readNative('slot version recovery: After retry -> Edited relay')
  }
  assert(same(snapshot(source),before))
  snapshot('.')
}
