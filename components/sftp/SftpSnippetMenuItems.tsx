import React from "react";
import { FileCode } from "lucide-react";
import type { SftpSnippetMenu, SftpSnippetTarget } from "../../domain/sftpSnippetMenu";
import {
  ContextMenuItem,
  ContextMenuSub,
  ContextMenuSubContent,
  ContextMenuSubTrigger,
} from "../ui/context-menu";

interface SftpSnippetMenuItemsProps {
  menu?: SftpSnippetMenu;
  /** Read on click so the selection is current, not the one from render time. */
  getTarget: () => SftpSnippetTarget;
  label: string;
}

/** "Scripts" submenu listing the command snippets enabled for the SFTP menu. */
export const SftpSnippetMenuItems: React.FC<SftpSnippetMenuItemsProps> = ({ menu, getTarget, label }) => {
  if (!menu || menu.snippets.length === 0) return null;
  return (
    <ContextMenuSub>
      {/* React bubbles portal clicks to the file list, which clears its selection. */}
      <ContextMenuSubTrigger onClick={(event) => event.stopPropagation()}>
        <FileCode size={14} className="mr-2" />{label}
      </ContextMenuSubTrigger>
      <ContextMenuSubContent className="max-h-80 max-w-72 overflow-y-auto">
        {menu.snippets.map((snippet) => (
          <ContextMenuItem key={snippet.id} onClick={() => menu.onRun(snippet, getTarget())}>
            <span className="truncate">{snippet.label}</span>
          </ContextMenuItem>
        ))}
      </ContextMenuSubContent>
    </ContextMenuSub>
  );
};
