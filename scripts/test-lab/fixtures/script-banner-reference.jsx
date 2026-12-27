import React,{useCallback,useState} from 'react';
import {createRoot} from 'react-dom/client';
import {I18nProvider} from '@/application/i18n/I18nProvider';
import {setVaultInitialized} from '@/application/state/vaultInitStore';
import {TooltipProvider} from '@/components/ui/tooltip';
import {ScriptAutomationRoot} from '@/components/scripts/ScriptAutomationRoot';
import Terminal from '@/components/Terminal';
import {getScriptRuns,runAutomationScript} from '@/application/state/scriptAutomationCoordinator';
import {normalizeTerminalSettings} from '@/domain/models/terminal';
import {TERMINAL_THEMES} from '@/infrastructure/config/terminalThemes';

setVaultInitialized(true);
const host=__SPLIT_REMOTE__, empty=[];
const configs=['A','B'].map(name=>({...normalizeTerminalSettings({}),verifyHostKeys:false,showHostInfoBar:name==='A'}));
const command={
  A: `await nct.screen.sendLine("tty >/tmp/banner-A-tty; while test ! -f /tmp/release-A; do sleep 0.1; done; printf 'BAN%s\\\\n' NER-READY");
      nct.progress.start('Deploy stages', 5);
      nct.progress.set(3,'Waiting for worker');
      await nct.screen.waitForText('BANNER-READY',20000);
      nct.progress.done();
      await nct.screen.sendLine('printf ack >/tmp/banner-A-finish');`,
  B: `await nct.screen.sendLine("tty >/tmp/banner-B-tty; printf fake-pri"+"vate >/tmp/banner-secret",{sensitive:true});
      await nct.sleep(2400);
      throw new Error("remote script failed its check");`,
  C: `await nct.screen.sendLine('printf unrelated >/tmp/banner-C-finish');`
};
function Fixture(){
  const [ids,setIds]=useState([]);
  const [statuses,setStatuses]=useState({});
  const statusChange=useCallback((id,status)=>setStatuses(all=>({...all,[id]:status})),[]);
  window.state={ids,statuses};
  window.scriptRuns=getScriptRuns;
  function run(name,idx){void runAutomationScript({sessionId:ids[idx],initiatedBy:'user',
    sessionMeta:{connected:statuses[ids[idx]]==='connected',name:host.label,hostname:host.hostname,username:host.username},
    snippet:{id:name,label:'Script '+name,kind:'script',targetsAllHosts:true,command:command[name]}});}
  return <><ScriptAutomationRoot/><header>
    <button onClick={()=>setIds([crypto.randomUUID(),crypto.randomUUID()])}>Connect</button>
    {['A','B','C'].map(name=><button key={name} onClick={()=>run(name,name==='A'?0:1)}>Run {name}</button>)}
  </header><main style={{display:'flex',width:'100%',height:620}}>
    {ids.map((id,idx)=><section key={id} data-pane={idx} style={{width:'50%',height:'100%'}}>
      <Terminal host={host} keys={empty} snippets={empty} identities={empty} sessionId={id}
        isVisible vaultInitializedOverride theme="dark" fontFamilyId="menlo" fontSize={14}
        terminalTheme={TERMINAL_THEMES[0]} terminalSettings={configs[idx]} onStatusChange={statusChange}/>
    </section>)}</main></>;
}
createRoot(document.getElementById('root')).render(<I18nProvider locale="en"><TooltipProvider><Fixture/></TooltipProvider></I18nProvider>);
