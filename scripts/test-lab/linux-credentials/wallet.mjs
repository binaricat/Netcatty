import {spawn,execFileSync} from 'node:child_process'
import {setTimeout as delay} from 'node:timers/promises'

import assert from 'node:assert/strict'
import fs from 'node:fs'
export async function testWallet({run,bus,launch,source,compat,password}) {
  Object.assign(process.env,{XDG_CURRENT_DESKTOP:'KDE',KDE_SESSION_VERSION:'5',KDE_FULL_SESSION:'true'})
  const root='/tmp/lab/kde'
  const lib=root+'/lib/x86_64-linux-gnu'
  const wallet=spawn(root+'/bin/kwalletd5',[],{env:{...process.env,LD_LIBRARY_PATH:lib,QT_PLUGIN_PATH:lib+'/qt5/plugins',XDG_DATA_DIRS:root+'/share:/usr/share'},stdio:['ignore','ignore','inherit']})
  await delay(1200)
  const owners=bus('list').split('\n')
  for(const name of ['org.kde.kwalletd5','org.freedesktop.secrets']) {
    assert(owners.some(line=>line.split(/\s+/)[0]===name && line.split(/\s+/)[1]===String(wallet.pid)))
  }
  const monitor=spawn('dbus-monitor',['--session','--profile',"type='method_call',interface='org.kde.KWallet'","type='method_call',interface='org.freedesktop.Secret.Service'"])
  let methods=''
  monitor.stdout.on('data',b=>{methods+=b.toString()})
  const result=run('valid')
  await delay(5500)
  const x=(...args)=>execFileSync('xdotool',args,{encoding:'utf8'}).trim()
  const id=x('search','--onlyvisible','--name','.*').split('\n').find(id=>x('getwindowname',id)==='KDE Wallet Service')
  x('windowfocus',id)
  x('mousemove','--window',id,'135','167','click','1','key','Return')
  await delay(800)
  for(const key of ['Tab','Return']) {
    assert.equal(x('getwindowfocus','getwindowname'),'KDE Wallet Service')
    assert.equal(x('getwindowfocus','getwindowpid'),String(wallet.pid))
    execFileSync('xdotool',['type','--file','-'],{input:password})
    x('key',key)
  }
  assert(await result===true)
  assert(methods.includes('org.kde.KWallet\twritePassword'))
  console.log('native v11')
  const call=(method,...args)=>bus('call','org.kde.kwalletd5','/modules/kwalletd5','org.kde.KWallet',method,...args)
  const app='netcatty-gpui'
  const handle=call('open','sxs','kdewallet','0',app).split(' ')[1]
  assert.equal(call('entryList','iss',handle,'Chromium Keys',app),'as 1 "Chromium Safe Storage"')
  console.log('KWallet metadata: Chromium Keys / Chromium Safe Storage')
  methods=''
  call('closeAllWallets')
  assert.equal(call('isOpen','s','kdewallet'),'b false')
  await launch('offline',false,{DBUS_SESSION_BUS_ADDRESS:'unix:path=/run/lab/absent'})
  await launch('kwallet-locked')
  assert(!methods.includes('org.kde.KWallet\treadPassword'))
  assert.equal(call('isOpen','s','kdewallet'),'b false')
  const retry=run('read')
  await delay(5500)
  const prompt=x('search','--onlyvisible','--name','.*').split('\n').find(id=>x('getwindowname',id)==='KDE Wallet Service')
  assert(prompt)
  x('windowfocus',prompt)
  assert.equal(x('getwindowfocus','getwindowpid'),String(wallet.pid))
  execFileSync('xdotool',['type','--file','-'],{input:password})
  x('key','Return')
  assert(await retry===true)
  assert(methods.includes('org.kde.KWallet\treadPassword'))
  console.log('cold read OK')
  methods=''
  await launch('kwallet-unlocked')
  assert(!methods.includes('org.kde.KWallet\treadPassword'))
  assert(await run('read')===true,'Electron rollback after unlocked refusal')
  console.log('Electron rollback: original label, references and five fields match')
  methods=''
  fs.renameSync(source,'native-wallet-source')
  const protectedResult=await compat('valid')
  assert(methods.includes('org.freedesktop.Secret.Service\tSearchItems'))
  assert(protectedResult==='unprotected','unexpected compatibility backend result')
  console.log('compat: unprotected; refused to persist')
  console.log(execFileSync('/tmp/lab/read-native',['--probe-target'],{input:crypto.randomUUID(),encoding:'utf8',timeout:15000}).trim())
  monitor.kill()
  wallet.kill()
}
