import React, { useId, useRef } from "react";
import { Loader2 } from "lucide-react";
import type { SftpExtractDialogState } from "../../application/state/sftp/useSftpExtractDialog";
import { resolveExtractDirectory } from "../../domain/sftpArchive";
import { Button } from "../ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "../ui/dialog";
import { Input } from "../ui/input";
import { Label } from "../ui/label";

interface SftpExtractArchiveDialogProps {
  state: SftpExtractDialogState | null;
  t: (key: string, params?: Record<string, unknown>) => string;
  onClose: () => void;
  onFolderChange: (folder: string) => void;
  onSubmit: (overwrite?: boolean) => Promise<void>;
}

export function SftpExtractArchiveDialog({
  state, t, onClose, onFolderChange, onSubmit,
}: SftpExtractArchiveDialogProps) {
  const id = useId();
  const folderRef = useRef<HTMLInputElement>(null);
  const destination = state ? resolveExtractDirectory(state.folder, state.archivePath) : null;
  return (
    <Dialog open={!!state} onOpenChange={(open) => { if (!open) onClose(); }}>
      <DialogContent
        className="sm:max-w-md"
        hideCloseButton={state?.busy}
        aria-describedby={`${id}-description`}
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          folderRef.current?.focus();
        }}
        onEscapeKeyDown={(event) => { if (state?.busy) event.preventDefault(); }}
        onInteractOutside={(event) => { if (state?.busy) event.preventDefault(); }}
      >
        <DialogHeader>
          <DialogTitle>{t("sftp.extractTo.title")}</DialogTitle>
          <DialogDescription>
            <span id={`${id}-description`} className="break-words">
              {t("sftp.extractTo.description", { fileName: state?.fileName ?? "" })}
            </span>
          </DialogDescription>
        </DialogHeader>
        {state && (
          <>
            <div className="space-y-2">
              <Label htmlFor={`${id}-folder`}>{t("sftp.extractTo.folder")}</Label>
              <Input
                ref={folderRef}
                id={`${id}-folder`}
                value={state.folder}
                disabled={state.busy}
                spellCheck={false}
                aria-invalid={!!state.error}
                aria-describedby={state.error ? `${id}-error` : undefined}
                onChange={(event) => onFolderChange(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && !event.nativeEvent.isComposing && !state.confirmOverwrite) {
                    event.preventDefault();
                    void onSubmit();
                  }
                }}
              />
            </div>
            {destination && (
              <div className="space-y-1 text-xs text-muted-foreground">
                <div>{t("sftp.extractTo.destination")}</div>
                <div className="break-all font-mono">{destination}</div>
              </div>
            )}
            {state.error && <p id={`${id}-error`} role="alert" className="break-words text-xs text-destructive">{state.error}</p>}
            {state.confirmOverwrite && (
              <div role="alert" className="space-y-1 rounded-md border border-destructive/30 bg-destructive/5 p-3 text-sm">
                <p className="font-medium">{t("sftp.extractTo.overwriteTitle")}</p>
                <p className="break-words text-muted-foreground">{t("sftp.extractTo.overwriteDescription")}</p>
              </div>
            )}
            <DialogFooter>
              <Button variant="outline" size="sm" disabled={state.busy} onClick={onClose}>
                {t("common.cancel")}
              </Button>
              <Button
                size="sm"
                variant={state.confirmOverwrite ? "destructive" : "default"}
                disabled={state.busy || !state.folder.trim()}
                onClick={() => void onSubmit(state.confirmOverwrite)}
              >
                {state.busy && <Loader2 size={14} className="mr-2 animate-spin" />}
                {t(state.busy ? "sftp.extractTo.extracting" : state.confirmOverwrite ? "sftp.extractTo.overwrite" : "sftp.extractTo.submit")}
              </Button>
            </DialogFooter>
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}
