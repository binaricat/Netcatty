import React, { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { I18nProvider, useI18n } from "@/application/i18n/I18nProvider";
import { useVaultState } from "@/application/state/useVaultState";
import { saveWorkSurfaceHostDraft, useWorkSurfaceHostEditor } from "@/application/state/useWorkSurfaceHostEditor";
import { LocalShellHostDetailsPanel } from "@/components/LocalShellHostDetailsPanel";
import { ToastProvider, toast } from "@/components/ui/toast";
import { TooltipProvider } from "@/components/ui/tooltip";
import { STORAGE_KEY_HOSTS } from "@/infrastructure/config/storageKeys";

function Panel({ hosts, updateHosts }) {
  const { t } = useI18n();
  const vault = location.hash !== "#work";
  const initial = hosts.find(host => host.id === sessionStorage.getItem("local-shell-fixture-id"));
  const [vaultOpen, setVaultOpen] = useState(true);
  const pending = useRef();
  const work = useWorkSurfaceHostEditor({
    hosts,
    onUpdateHosts: update => { pending.current = updateHosts(update); },
    onSaved: mode => {
      if (mode === "edit") toast.success(t("terminal.layer.hostTree.hostSavedNextConnection"));
    },
  });
  function open() {
    if (vault) setVaultOpen(true);
    else if (initial) work.openEdit(initial);
    else work.openNew();
  }
  useEffect(() => { open(); }, []);
  const save = async host => {
    if (vault) {
      const target = initial ? {mode: "edit", openedHost: initial} : {mode: "new"};
      pending.current = updateHosts(previous => saveWorkSurfaceHostDraft(previous, target, host) ?? previous);
      setVaultOpen(false);
    } else {
      work.save(host);
    }
    await pending.current;
    sessionStorage.setItem("local-shell-fixture-id", host.id);
    const stored = JSON.parse(localStorage.getItem(STORAGE_KEY_HOSTS)).find(entry => entry.id === host.id);
    if (!stored) throw Error("Saved host is missing from vault storage");
    window.savedCommand = {id: host.id, value: stored.startupCommand ?? null,
      hasStartDir: Object.hasOwn(stored, "localStartDir"), startDir: stored.localStartDir};
  };
  return <div style={{position: "absolute", inset: "40px 0 0", display: "flex", justifyContent: "flex-end"}}>
    {(vault ? vaultOpen : work.target) ? <LocalShellHostDetailsPanel
      initialData={vault ? initial : work.target.openedHost} onSave={save} onCancel={() => {}}
      layout={vault ? "inline" : "overlay"} resizable onSaveAndConnect={vault ? save : undefined} />
      : <button id="reopen" onClick={open}>Reopen saved host</button>}
  </div>;
}

function Fixture() {
  const {isInitialized, hosts, updateHosts} = useVaultState({syncConnectionLogTerminalData: false});
  return isInitialized && <Panel hosts={hosts} updateHosts={updateHosts} />;
}

createRoot(document.getElementById("root")).render(
  <I18nProvider locale="en"><TooltipProvider><ToastProvider><Fixture /></ToastProvider></TooltipProvider></I18nProvider>
);
