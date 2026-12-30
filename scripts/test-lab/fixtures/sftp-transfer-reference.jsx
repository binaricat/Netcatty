import React, {useRef} from "react";
import {createRoot} from "react-dom/client";
import {I18nProvider, useI18n} from "@/application/i18n/I18nProvider";
import {TooltipProvider} from "@/components/ui/tooltip";
import {SftpFileRow} from "@/components/sftp/SftpFileRow";
import {TreeNode} from "@/components/sftp/SftpPaneTreeNode";
import {useSftpViewFileOps} from "@/components/sftp/hooks/useSftpViewFileOps";

const noop = () => {};

function Fixture({paths}) {
  const {t} = useI18n();
  const sftp = useRef({
    leftPane:{connection:{id:"local",currentPath:paths.local,hostId:"local",isLocal:true}},
    rightPane:{connection:{id:"ssh",currentPath:paths.remote,hostId:"ssh",isLocal:false}},
    openEntry:(side,entry)=>window.sftpFixture.navigate(side,entry),
    startTransfer:(...args)=>window.sftpFixture.transfer(args)
  });
  const handlers = useSftpViewFileOps({sftpRef:sftp,behaviorRef:useRef("transfer"),
    autoSyncRef:useRef(false),getOpenerForFileRef:useRef(noop),t});
  return <main>{["left","right"].map(side=>{
    const prefix = side==="left"?"local":"remote";
    const open=side==="left"?handlers.onOpenEntryLeft:handlers.onOpenEntryRight;
    return <section key={side} data-side={side} style={{width:510}}>
      <SftpFileRow entry={{name:prefix+"-list.txt",type:"file",size:10,modifyTime:1}}
        index={0} visibleColumns={{}} columnWidths={{name:360}} onSelect={noop} onOpen={open} />
      <SftpFileRow entry={{name:"nested",type:"directory",size:0,modifyTime:1}}
        index={1} visibleColumns={{}} columnWidths={{name:360}} onSelect={noop} onOpen={open} />
      <TreeNode entry={{name:prefix+"-tree.txt",type:"file",size:10,modifyTime:1}}
        entryPath={paths[prefix]+"/nested/"+prefix+"-tree.txt"} depth={1}
        visibleColumns={{}} columnTemplate="1fr" onNodeClick={noop} onOpenEntry={open} />
    </section>;
  })}</main>;
}
window.sftpFixture.paths().then(paths=>createRoot(document.getElementById("root")).render(
  <I18nProvider locale="en"><TooltipProvider><Fixture paths={paths} /></TooltipProvider></I18nProvider>));
