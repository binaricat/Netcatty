const assert=require('node:assert/strict');
const fs=require('node:fs');
const {execFileSync}=require('node:child_process');
module.exports=async({child,main,until,trace})=>{
 const x=(...args)=>execFileSync('xdotool',args.map(String),{encoding:'utf8'}).trim();
 const by=t=>`[...document.querySelectorAll('button,[role=option]')].find(n=>n.textContent.trim()===${JSON.stringify(t)} && n.getBoundingClientRect().width)`;
 const q=s=>`document.querySelector(${JSON.stringify(s)})`;
 async function click(expr){
    const xy=await until('visible '+expr,()=>main(`(()=>{const e=${expr};if(!e)return;e.scrollIntoView({block:'nearest'});const r=e.getBoundingClientRect(),x=Math.round(r.x+r.width/2),y=Math.round(r.y+r.height/2);return e.contains(document.elementFromPoint(x,y))&&[x,y]})()`));
    const xid=x('search','--all','--onlyvisible','--pid',child.pid,'--name','.+').split(/\s+/)[0];
    x('windowraise',xid,'windowfocus','--sync',xid,'mousemove','--window',xid,...xy,'click',1);
 }
 await click(q('[data-vault-nav-item=keys]'));
 await click('('+by('New Key')+').nextElementSibling');await click(by('Generate Key'));
 await click(q('#generate-key-label'));x('type','--clearmodifiers','--','Token fixture');
 const keys=()=>main("JSON.parse(localStorage.getItem('netcatty_keys_v1')) || []");
 const before=(await keys()).map(k=>k.id);
 for (const [type,opts] of [['ED25519-SK',[]],['ECDSA-SK',['resident','verify-required']]]) {
    await click(q('#generate-key-type'));await click(by(type));
    if(type==='ED25519-SK') {
      for (const [label,selector] of [['Resident key','#fido-resident'],['Verify required','#fido-verify-required'],
          ['Generate & Save','[data-section=keychain-generate-form] > button']]) {
        const size=await main(`(()=>{const rect=${q(selector)}.getBoundingClientRect();return [rect.width,rect.height]})()`);
        console.log(label,size);
      }
    }
    if(opts.length){await click(q('#fido-resident'));await click(q('#fido-verify-required'));}
    const file=trace;
    const size=fs.existsSync(file)?fs.statSync(file).size:0;
    await click(q('[data-section=keychain-generate-form] > button'));
    if(process.env.NETCATTY_FIDO_PENDING === '1') {
      const marker=ext=>trace.replace(/\.jsonl$/, ext);
      await until('pending security-key enrollment',()=>fs.existsSync(marker('.started')));
      x('key','Escape'); await new Promise(resolve=>setTimeout(resolve,200));
      assert.equal(await main('document.querySelector("#generate-key-label")?.value'),'Token fixture');
      await click(by('New Identity'));
      for(const [name,value] of [['Label','Separate identity'],['Username','independent-user']]) {
        await click(q('input[placeholder="'+name+'"]')); x('type','--clearmodifiers','--',value);
      }
      fs.writeFileSync(marker('.release'),'');
      await until('OpenSSH has no device',()=>fs.existsSync(trace) && JSON.parse(fs.readFileSync(trace,'utf8')).deviceMissing);
      await until('window reported device error',()=>main("document.body.innerText.includes('device not found')"));
      assert.equal(await main("document.querySelector('input[placeholder=Label]').value"),'Separate identity');
      await click(by('Save'));
      const identity=await until('separate identity persisted',()=>main("JSON.parse(localStorage.getItem('netcatty_identities_v1'))?.find(i=>i.label==='Separate identity')"));
      assert.equal(identity.username,'independent-user');
      assert.deepEqual((await keys()).map(k=>k.id),before);
      console.log('Pending enrollment kept its form on Escape, allowed a separate identity edit and committed only that identity.');
      return;
    }
    const arg=await until('real ssh-keygen invocation',()=>fs.existsSync(file)&&fs.statSync(file).size>size&&JSON.parse(fs.readFileSync(file,'utf8').trim().split('\n').pop()));
    assert(arg.exit !== 0 && arg.deviceMissing);assert.equal(arg.algorithm,type.toLowerCase());assert.deepEqual(arg.options,opts);assert(arg.emptyPass);assert.equal(arg.comment,'Token fixture@netcatty');
    const detail=await until('visible hardware-enrollment failure',()=>main("document.body.innerText.split('\\n').find(s=>/FIDO2 key generation failed/i.test(s))"));
    await until('generation completed',()=>main("!document.querySelector('[data-section=keychain-generate-form] > button').disabled"));
    assert.equal(await main('document.querySelector("#generate-key-label").value'),'Token fixture');
    assert.deepEqual((await keys()).map(k=>k.id),before);console.log(type,JSON.stringify(opts),detail);
 }
 for (const [type,sizeLabel,bits] of [['RSA','2048 bits',2048],['ECDSA','P-384',384]]) {
    await click(q('#generate-key-type')); await click(by(type));
    await click(q('#generate-key-size')); await click(by(sizeLabel));
    const label=type+' size fixture';
    await click(q('#generate-key-label')); x('key','ctrl+a'); x('type','--clearmodifiers','--',label);
    await click(q('[data-section=keychain-generate-form] > button'));
    const key=await until('generated key stored', async()=> (await keys()).find(key=>key.label===label));
    const inspected=execFileSync('ssh-keygen',['-l','-f','-'],{input:key.publicKey+'\n', encoding:'utf8'});
    assert.equal(key.type,type); assert.equal(key.keySize,bits); assert.equal(Number(inspected.split(' ')[0]),bits);
    console.log(type,bits,'bits matched the actual generated public key and stored metadata');
    if(type==='RSA'){await click('('+by('New Key')+').nextElementSibling'); await click(by('Generate Key'));}
 }
};
