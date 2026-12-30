import React, {useCallback, useState} from 'react';
import {createRoot} from 'react-dom/client';
import {I18nProvider} from './application/i18n/I18nProvider';
import {TooltipProvider} from './components/ui/tooltip';
import {AIStateProvider, AIStateMaintenanceHost, AIChatPanelsHost} from './components/terminalLayer/TerminalLayerSupport';
import {getAISessionsSnapshot} from './application/state/aiSessionsStore';
import {setLatestAISessionsSnapshot, setLatestAIActiveSessionMapSnapshot} from './application/state/aiStateSnapshots';

const key = 'workspace:work';
const chats = [
  ['older','workspace','work','Anchored message',10],
  ['newer','terminal','term','Inherited message',20],
].map(([id,type,targetId,content,time]) => ({
  id,title:id==='older'?'Older':'Newer',agentId:'catty',scope:{type,targetId},
  messages:[{id:id+'-message', role:'user',content,timestamp:time}], createdAt:time,updatedAt:time,
}));
localStorage.setItem('netcatty_ai_sessions_v1',JSON.stringify(chats));
setLatestAISessionsSnapshot(chats);
setLatestAIActiveSessionMapSnapshot({});
window.inspectActive = () => getAISessionsSnapshot().activeSessionIdMap[key];
window.inspectChat = () => getAISessionsSnapshot().sessions.find(chat=>chat.id==='newer');
function Fixture() {
  const [workspace,setWorkspace] = useState({id:'work',title:'Workspace',anchorChatId:'older',focusedSessionId:'term',
    root:{id:'one',type:'pane',sessionId:'term'}});
  const filled = workspace.root.type==='pane';
  const members = filled ? [{sessionId:'term',status:'connected'}] : [];
  const live = new Set(filled?['work','term']:['work']);
  const setAnchor = useCallback((id,chat) => setWorkspace(prev =>
    prev.id===id && prev.anchorChatId!==chat ? {...prev,anchorChatId:chat} : prev), []);
  window.workspace=workspace;
  const context={scopeType:'workspace',scopeTargetId:'work',scopeLabel:'Workspace',scopeHostIds:[],
    focusedSessionId:workspace.focusedSessionId,terminalSessions:members};
  return <I18nProvider><TooltipProvider><AIStateProvider>
    <button id="close-member" onClick={()=>setWorkspace(prev=>({...prev,focusedSessionId:undefined,
      root:{id:'empty',type:'split',direction:'vertical',children:[],sizes:[]}}))}>Close last member</button>
    <AIStateMaintenanceHost workspaces={[workspace]} validAIScopeTargetIds={live}/>
    <AIChatPanelsHost mountedTabIds={['work']} activeTabId="work" activeSidePanelTab="ai"
      liveScopeTargetIds={live} contextsByTabId={new Map([['work',context]])} resolveExecutorContext={()=>({})}
      notes={[]} hosts={[]} snippets={[]} workspaces={[workspace]} onSetWorkspaceAnchorChat={setAnchor}/>
  </AIStateProvider></TooltipProvider></I18nProvider>;
}
createRoot(document.getElementById('root')).render(<Fixture/>);
