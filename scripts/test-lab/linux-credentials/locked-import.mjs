import assert from 'node:assert/strict'
import {execFileSync,spawn,spawnSync} from 'node:child_process'
import {once} from 'node:events'
import fs from 'node:fs'
import {setTimeout as delay} from 'node:timers/promises'

export async function exercise({pass,wrong,source,native,readNative,verify}) {
  assert(process.getuid()===65534 && process.cwd()==='/home/lab')
  const xdo=(...args)=>execFileSync('xdotool',args,{encoding:'utf8'}).trim()
  const close=id=>execFileSync('python3',['-B','-c',`import sys; sys.path.insert(0,'/tmp/lab'); from native_x11 import X11Window; X11Window.request_close(type('Window',(),{'window':sys.argv[1]})())`,id])
  const absent=()=>{
    verify()
    assert(!fs.existsSync(native)||fs.readdirSync(native).every(n=>n==='vault.lock'))
  }
  const lock=JSON.parse(fs.readFileSync(source+'/app-lock-settings.json'))
  assert(lock.enabled && !lock.systemUnlockEnabled && lock.timeoutMinutes===5)
  const interrupt=process.argv[2]==='candidate-locked-interrupt'
  for(const stage of interrupt?['interrupt']:['cancel','wrong','retry']) {
    const trace='/tmp/trace-'+stage
    const inject=interrupt?['-e','inject=renameat2:signal=SIGKILL:error=EIO:when=2']:[]
    const proc=spawn('strace',['-qq','-f','-s','0','-e','trace=connect,sendto,sendmsg,renameat2',...inject,'-o',trace,'/tmp/lab/gpui'],{stdio:'ignore'})
    const exit=once(proc,'exit')
    const id=execFileSync('timeout',['20','xdotool','search','--sync','--onlyvisible','--name','Netcatty'],{encoding:'utf8'}).trim().split('\n')[0]
    xdo('windowfocus',id)
    async function expect(word) {
      let text=''
      for(let i=0;i<35;i++) {
        await delay(400)
        const image=execFileSync('import',['-window',id,'png:-'])
        text=execFileSync('tesseract',['stdin','stdout','--psm','6'],{input:image,encoding:'utf8',stdio:['pipe','pipe','ignore']}).toLowerCase().replace(/\s+/g,' ')
        assert(!/jump|service.invalid|target.invalid|vaults/.test(text))
        if(text.includes(word)) return
      }
      throw Error('Missing '+word)
    }
    function submit(value) {
      assert.equal(xdo('getwindowfocus'),id)
      execFileSync('xdotool',['type','--delay','12','--file','-'],{input:value})
      xdo('key','Return')
    }
    await expect('is locked')
    absent()
    if(stage!=='cancel') {
      submit(wrong)
      await expect('incorrect')
      absent()
    }
    assert(!fs.readFileSync(trace,'utf8').includes('AF_INET'))
    if(interrupt) {
      submit(pass)
      assert.equal((await exit)[1],'SIGKILL')
      assert(fs.existsSync(native+'/.electron-first-window') && fs.existsSync(native+'/vault.json') && !fs.existsSync(native+'/settings.json'))
      verify()
      console.log('interrupted between vault and lock settings publication; receipt intact')
      break
    }
    if(stage==='retry') {
      submit(pass)
      const main=execFileSync('timeout',['45','xdotool','search','--sync','--onlyvisible','--name','Vaults'],{encoding:'utf8'}).trim().split('\n')[0]
      assert.notEqual(main,id)
      let ready=false
      for(let i=0;i<30&&!ready;i++) {
        await delay(400)
        const image=execFileSync('import',['-window',main,'png:-'])
        const text=execFileSync('tesseract',['stdin','stdout','--psm','11'],{input:image,encoding:'utf8',stdio:['pipe','pipe','ignore']})
        ready=/jump/i.test(text) && !/is locked/i.test(text)
      }
      assert(ready,'single authorization must expose the normal host list')
      close(main)
      await Promise.race([exit,delay(10000).then(()=>{throw Error('Close timed out')})])
    } else close(id)
    assert.equal((await exit)[0],0)
    verify()
    console.log(stage,'no source changes, preauthorization network calls or visible host markers')
  }
  for(const stage of ['first','cold']) {
    const app=spawn('/tmp/lab/gpui',[],{stdio:'ignore'})
    const exit=once(app,'exit')
    execFileSync('python3',['-B','/tmp/lab/edit.py',String(app.pid),'imported-lock'],{input:wrong+'\n'+pass+'\n',timeout:60000})
    assert.equal((await exit)[0],0)
    const prefs=JSON.parse(fs.readFileSync(native+'/settings.json'))
    assert(prefs.settings.appLockEnabled && prefs.settings.appLockTimeoutMinutes===5)
    assert.deepEqual(prefs.appLockVerifier,lock.passwordVerifier)
    const rows=JSON.parse(fs.readFileSync(native+'/vault.json')).localStorage
    const hosts=rows.netcatty_hosts_v1
    assert.deepEqual(hosts.map(h=>h.id).sort(),['jump','service','target'])
    const target=hosts.find(h=>h.id==='target'),svc=hosts.find(h=>h.id==='service')
    assert(target.hostChain.hostIds.join()==='jump' && target.identityFileId===rows.netcatty_keys_v1[0].id)
    assert(svc.identityId===rows.netcatty_identities_v1[0].id && svc.proxyProfileId===rows.netcatty_proxy_profiles_v1[0].id)
    readNative(stage)
    verify()
    assert.equal(spawnSync('/tmp/lab/gpui',['--export-electron-vault'],{timeout:30000}).status,1)
    assert(!fs.existsSync('Netcatty-Electron-Export'))
    console.log(stage,'locked, wrong password rejected, three hosts and references intact; CLI refused')
  }
}
