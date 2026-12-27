import React, {useState} from "react";
import {createRoot} from "react-dom/client";
import {I18nProvider} from "@/application/i18n/I18nProvider";
import {TooltipProvider} from "@/components/ui/tooltip";
import {terminalReconnectRegistry} from "@/application/state/terminalReconnectRegistry";
import {setVaultInitialized} from "@/application/state/vaultInitStore";
import {normalizeTerminalSettings} from "@/domain/models/terminal";
import {TERMINAL_THEMES} from "@/infrastructure/config/terminalThemes";
import Terminal from "@/components/Terminal";

setVaultInitialized(true);
const empty = [];
const settings = {...normalizeTerminalSettings({}), startupCommandDelayMs:0};
window.loginStatus = {};
window.reconnectLoginProbe = id => terminalReconnectRegistry.request(id);
function observe(id,status) { window.loginStatus[id] = status; }

function Fixture() {
  const [items,setItems] = useState([]);
  const [active,setActive] = useState("");
  window.openLoginProbe = item => {
    setItems(current => [...current,item]);
    setActive(item.id);
  };
  return items.map(item => {
    const visible = active === item.id;
    return <section key={item.id} id={item.id} style={{width:850,height:510,display:visible?"block":"none"}}>
      <Terminal sessionId={item.id} host={item.host} serialConfig={item.serialConfig}
        isVisible={visible} isFocused={visible} vaultInitializedOverride
        keys={empty} identities={empty} snippets={empty} theme="dark" fontFamilyId="menlo" fontSize={14}
        terminalTheme={TERMINAL_THEMES[0]} terminalSettings={settings} onStatusChange={observe} />
    </section>;
  });
}
createRoot(document.getElementById("root")).render(<I18nProvider locale="en"><TooltipProvider><Fixture/></TooltipProvider></I18nProvider>);
