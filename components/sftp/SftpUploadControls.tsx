import { ArrowDown, FileUp, FolderUp, Upload } from "lucide-react";
import { useCallback, useRef } from "react";
import { cn } from "../../lib/utils";
import {
  ContextMenuItem,
  ContextMenuSub,
  ContextMenuSubContent,
  ContextMenuSubTrigger,
} from "../ui/context-menu";
import {
  getSftpCurrentDirUploadFilesLabelKey,
  getSftpCurrentDirUploadFolderLabelKey,
  shouldShowSftpUploadFilesMenu,
  shouldShowSftpUploadFolderMenu,
  type SftpUploadSubdirectoryTarget,
} from "./sftpUploadMenu";

type Translate = (key: string, params?: Record<string, unknown>) => string;
type UploadAction = (targetPath?: string) => Promise<void> | void;

export function useSftpUploadPicker(
  isLocal: boolean,
  onUploadFiles?: (files: FileList, targetPath?: string) => Promise<void> | void,
  onUploadFolder?: UploadAction,
) {
  const inputRef = useRef<HTMLInputElement>(null);
  const targetRef = useRef<string | undefined>(undefined);
  const pickFiles = useCallback((targetPath?: string) => {
    const input = inputRef.current;
    if (!input) return;
    targetRef.current = targetPath;
    input.value = "";
    input.click();
  }, []);
  const filesEnabled = shouldShowSftpUploadFilesMenu({ isLocal, hasFileListUpload: !!onUploadFiles });
  const folderEnabled = shouldShowSftpUploadFolderMenu({ isLocal, hasFolderUpload: !!onUploadFolder });

  return {
    uploadFiles: filesEnabled ? pickFiles : undefined,
    uploadFolder: folderEnabled ? onUploadFolder : undefined,
    uploadInput: filesEnabled && (
      <input
        ref={inputRef}
        type="file"
        multiple
        className="hidden"
        onChange={(event) => {
          const targetPath = targetRef.current;
          targetRef.current = undefined;
          const files = event.currentTarget.files;
          if (files?.length) void onUploadFiles?.(files, targetPath);
        }}
      />
    ),
  };
}

export function SftpUploadMenuItems({ t, uploadFiles, uploadFolder, target }: {
  t: Translate;
  uploadFiles?: UploadAction;
  uploadFolder?: UploadAction;
  target?: SftpUploadSubdirectoryTarget | null;
}) {
  if (!uploadFiles && !uploadFolder) return null;

  const items = (path?: string) => (
    <>
      {uploadFiles && (
        <ContextMenuItem onSelect={() => void uploadFiles(path)}>
          <FileUp size={14} className="mr-2 shrink-0" />
          {t(getSftpCurrentDirUploadFilesLabelKey(!!target && !path))}
        </ContextMenuItem>
      )}
      {uploadFolder && (
        <ContextMenuItem onSelect={() => void uploadFolder(path)}>
          <FolderUp size={14} className="mr-2 shrink-0" />
          {t(getSftpCurrentDirUploadFolderLabelKey(!!target && !path))}
        </ContextMenuItem>
      )}
    </>
  );

  return (
    <>
      {items()}
      {target && (
        <ContextMenuSub>
          <ContextMenuSubTrigger title={target.targetPath}>
            <Upload size={14} className="mr-2 shrink-0" />
            <span className="truncate">{t("sftp.context.uploadToFolder", { name: target.displayName })}</span>
          </ContextMenuSubTrigger>
          <ContextMenuSubContent>{items(target.targetPath)}</ContextMenuSubContent>
        </ContextMenuSub>
      )}
    </>
  );
}

export function SftpDropOverlay({ t, path, compact }: {
  t: Translate;
  path: string | null;
  compact: boolean;
}) {
  const label = path ? t("sftp.dropFilesToTarget", { path }) : t("sftp.dropFilesHere");
  return (
    <div
      data-sftp-drop-overlay="true"
      data-drop-target-path={path ?? ""}
      className={cn(
        "pointer-events-none absolute z-20 flex justify-center",
        compact ? "inset-x-0 bottom-3 px-3" : "inset-0 items-center bg-primary/5 px-4",
      )}
    >
      <div className={cn(
        "flex max-w-full items-center border border-primary/40 text-xs font-medium text-primary",
        compact
          ? "gap-2 rounded-md bg-background/95 px-3 py-1.5 shadow-md"
          : "flex-col gap-1.5 rounded-lg bg-background/90 px-4 py-3 shadow-sm",
      )}>
        <ArrowDown size={compact ? 14 : 24} className="shrink-0" />
        <span className="max-w-full truncate" title={label}>{label}</span>
      </div>
    </div>
  );
}
