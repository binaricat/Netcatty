import React, {useState} from "react";
import {createRoot} from "react-dom/client";
import Terminal from "@/components/Terminal";
import LogView from "@/components/LogView";
import {Terminal as XTerm} from "@xterm/xterm";
import {I18nProvider} from "@/application/i18n/I18nProvider";
import {TooltipProvider} from "@/components/ui/tooltip";
import {setVaultInitialized} from "@/application/state/vaultInitStore";
import {TERMINAL_THEMES} from "@/infrastructure/config/terminalThemes";
import {normalizeTerminalSettings} from "@/domain/models/terminal";
import {resolveKeyBindings} from "@/domain/customKeyBindings";
import {DEFAULT_KEY_BINDINGS} from "@/domain/models/keyBindings";
setVaultInitialized(true);
const open=XTerm.prototype.open;
XTerm.prototype.open=function(...args){window.activeXTerm=this;return open.apply(this,args)};
const host={id:"fixture",label:"Save: Bash",hostname:"localhost",protocol:"local",username:"",tags:[],os:"linux",
  localShell:"/bin/bash",localShellArgs:["--noprofile","--norc"],localStartDir:__LAB_DIR__};
const settings={...normalizeTerminalSettings({}),rightClickBehavior:"context-menu",showContextMenuOverFullscreenApps:true,forcePromptNewLine:false};
const noop=()=>{}, empty=[];
function Fixture(){
 const [connected,set]=useState(false),[log,replay]=useState(null);
 const [variant,change]=useState({scheme:"disabled",pane:false});
 window.menuVariant=change;
 window.showRecordedLog=raw=>replay({id:"capture",hostLabel:"Replay: Bash",hostname:"localhost",startTime:new Date(2020,0,2,3,4,5).getTime(),protocol:"local",status:"success",terminalData:raw});
 if(log)return <LogView log={log} isVisible onClose={()=>replay(null)} onUpdateLog={noop} defaultTerminalTheme={TERMINAL_THEMES[0]} defaultFontSize={14}/>;
 return <><header><button onClick={()=>set(true)}>Connect</button></header>
 {connected && <section data-menu-scheme={variant.scheme+":"+variant.pane} style={{width:"min(900px, 100vw)",height:520}}><Terminal host={host} keys={empty} snippets={empty} identities={empty} sessionId="screen-audit" sessionDisplayName={host.label} isVisible vaultInitializedOverride theme="dark" fontFamilyId="menlo" fontSize={14} terminalTheme={TERMINAL_THEMES[0]} terminalSettings={variant.wipe == null ? settings : {...settings,clearWipesScrollback:variant.wipe}}
   hotkeyScheme={variant.scheme === "pc-custom" ? "pc" : variant.scheme}
   keyBindings={variant.scheme === "pc-custom" ? DEFAULT_KEY_BINDINGS.map(binding =>
       binding.action === "pasteSelection" ? {...binding, pc:"Ctrl + Alt + Shift + PageDown"} : binding)
     : resolveKeyBindings(DEFAULT_KEY_BINDINGS, variant.custom ?? {})}
   inWorkspace={variant.pane} workspaceId={variant.pane ? "real-workspace" : undefined}
   onRename={variant.pane ? noop : undefined} onDetach={variant.pane ? noop : undefined}
   onAddSelectionToAI={variant.pane ? noop : undefined} onStatusChange={noop}/></section>}</>
}
createRoot(document.getElementById("root")).render(<I18nProvider locale="en"><TooltipProvider><Fixture/></TooltipProvider></I18nProvider>);
