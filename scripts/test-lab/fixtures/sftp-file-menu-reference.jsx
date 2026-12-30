import React, {useRef, useState} from "react";
import {createRoot} from "react-dom/client";
import {I18nProvider, useI18n} from "@/application/i18n/I18nProvider";
import {SftpPaneFileList} from "@/components/sftp/SftpPaneFileList";
import {TooltipProvider} from "@/components/ui/tooltip";

const entries = [
  {name:"netcatty-copy-proof.txt",type:"file",size:14,modifyTime:1},
  {name:"source folder",type:"directory",size:0,modifyTime:1}
];
function Fixture() {
  const {t} = useI18n();
  const [selected, select] = useState(new Set());
  const list = useRef(null);
  const pane = {connection:{id:"source",hostId:"host",currentPath:"/home/nctclone",isLocal:false},
    files:entries,selectedFiles:selected,connectionLogs:[],loading:false};
  return <div style={{width:720,height:520}}><SftpPaneFileList
    pane={pane} t={t} side="right" isPaneFocused={true} fileListRef={list}
    sorting={{visibleColumns:{},columnWidths:{name:300},sortOrder:"asc",sortField:"name"}}
    sortedDisplayFiles={entries} visibleRows={[]} rowHeight={26}
    onClearSelection={()=>select(new Set())} handleRowSelect={entry=>select(new Set([entry.name]))}
    handleRowOpen={entry=>{document.body.dataset.opened=entry.name;}} /></div>;
}
createRoot(document.getElementById("root")).render(<I18nProvider locale="en"><TooltipProvider><Fixture/></TooltipProvider></I18nProvider>);
