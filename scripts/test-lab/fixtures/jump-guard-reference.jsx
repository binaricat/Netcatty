import React, {useState} from "react";
import {createRoot} from "react-dom/client";
import {I18nProvider} from "@/application/i18n/I18nProvider";
import {TooltipProvider} from "@/components/ui/tooltip";
import {setVaultInitialized} from "@/application/state/vaultInitStore";
import Terminal from "@/components/Terminal";
import {normalizeTerminalSettings} from "@/domain/models/terminal";
import {TERMINAL_THEMES} from "@/infrastructure/config/terminalThemes";
import {resolveTerminalChainHosts} from "@/domain/terminalHostResolution";

setVaultInitialized(true);
const {bastion, target} = __LAB_HOST__;
const protocol = new URLSearchParams(location.search).get("hop");
const destination = protocol.endsWith("-destination") ? protocol.replace("-destination", "") : "ssh";
const hop = {...bastion, id: "hop-" + protocol, protocol:destination === "ssh" ? protocol : "ssh"};
const second = {...hop, id: `${hop.id}-second`};
const host = {...target, protocol:destination, hostChain: {hostIds: destination === "et" ? [hop.id, second.id] : [hop.id]}};
const chainHosts = resolveTerminalChainHosts({host, hosts:[host,hop,second], groupConfigs:[], proxyProfiles:[]});
const settings = {...normalizeTerminalSettings({}), verifyHostKeys:false};
const empty = [];
function Fixture() {
  const [opened, setOpened] = useState(false);
  const [status, setStatus] = useState("idle");
  return <><button onClick={()=>setOpened(true)}>Open target</button>
    <output>{status}</output>
    {opened && <section style={{height:520,width:900}}>
      <Terminal host={host} chainHosts={chainHosts} sessionId={"guard-" + protocol} keys={empty} identities={empty}
        snippets={empty} isVisible vaultInitializedOverride theme="dark" fontFamilyId="menlo" fontSize={14}
        terminalTheme={TERMINAL_THEMES[0]} terminalSettings={settings} onStatusChange={(_, value)=>setStatus(value)}/>
    </section>}</>;
}
createRoot(document.getElementById("root")).render(<I18nProvider locale="en"><TooltipProvider><Fixture/></TooltipProvider></I18nProvider>);
