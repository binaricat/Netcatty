import React, { useCallback, useEffect, useRef, useState } from "react";
import type { SftpFileEntry } from "../../../types";
import type { SftpPaneCallbacks, SftpDragCallbacks, SftpTransferSource } from "../SftpContext";
import { isNavigableDirectory } from "../utils";
import { toast } from "../../ui/toast";
import { startSftpFileDrag, localFileDragMoveEffect, getLocalFileDragSources, takeLocalFileDragSources, clearLocalFileDragForPane, type LocalDragSource } from "../../../application/state/sftp/localFileDrag";
import { joinPath } from "../../../application/state/sftp/utils";
import { hasExternalDropData, hasExternalFileTransfer } from "../sftpUploadMenu";

interface UseSftpPaneDragAndSelectParams {
  side: "left" | "right";
  pane: {
    id: string;
    selectedFiles: Set<string>;
    connection?: { currentPath: string; id: string; isLocal?: boolean } | null;
  };
  sortedDisplayFiles: SftpFileEntry[];
  draggedFiles: (SftpTransferSource & { side: "left" | "right" })[] | null;
  onDragStart: SftpDragCallbacks["onDragStart"];
  onReceiveFromOtherPane: SftpPaneCallbacks["onReceiveFromOtherPane"];
  onMoveEntriesToPath: SftpPaneCallbacks["onMoveEntriesToPath"];
  onUploadExternalFiles?: SftpPaneCallbacks["onUploadExternalFiles"];
  onOpenEntry: SftpPaneCallbacks["onOpenEntry"];
  onRangeSelect: SftpPaneCallbacks["onRangeSelect"];
  onToggleSelection: SftpPaneCallbacks["onToggleSelection"];
}

interface UseSftpPaneDragAndSelectResult {
  dragOverEntry: string | null;
  isDragOverPane: boolean;
  paneContainerRef: React.RefObject<HTMLDivElement>;
  handlePaneDragOver: (e: React.DragEvent) => void;
  handlePaneDragLeave: (e: React.DragEvent) => void;
  handlePaneDrop: (e: React.DragEvent) => Promise<void>;
  handleFileDragStart: (entry: SftpFileEntry, e: React.DragEvent) => void;
  handleEntryDragOver: (entry: SftpFileEntry, e: React.DragEvent) => void;
  handleEntryDrop: (entry: SftpFileEntry, e: React.DragEvent) => void;
  handleRowDragLeave: () => void;
  clearDragState: () => void;
  handleRowSelect: (entry: SftpFileEntry, index: number, e: React.MouseEvent) => void;
  handleRowOpen: (entry: SftpFileEntry) => void;
}

export const useSftpPaneDragAndSelect = ({
  side,
  pane,
  sortedDisplayFiles,
  draggedFiles,
  onDragStart,
  onReceiveFromOtherPane,
  onMoveEntriesToPath,
  onUploadExternalFiles,
  onOpenEntry,
  onRangeSelect,
  onToggleSelection,
}: UseSftpPaneDragAndSelectParams): UseSftpPaneDragAndSelectResult => {
  const [dragOverEntry, setDragOverEntry] = useState<string | null>(null);
  const [isDragOverPane, setIsDragOverPane] = useState(false);
  const paneContainerRef = useRef<HTMLDivElement>(null);
  const lastSelectedIndexRef = useRef<number | null>(null);

  const selectedFilesRef = useRef(pane.selectedFiles);
  selectedFilesRef.current = pane.selectedFiles;
  const sortedFilesRef = useRef(sortedDisplayFiles);
  sortedFilesRef.current = sortedDisplayFiles;
  const draggedFilesRef = useRef(draggedFiles);
  draggedFilesRef.current = draggedFiles;
  const onReceiveRef = useRef(onReceiveFromOtherPane);
  onReceiveRef.current = onReceiveFromOtherPane;
  const onMoveEntriesToPathRef = useRef(onMoveEntriesToPath);
  onMoveEntriesToPathRef.current = onMoveEntriesToPath;
  const onUploadRef = useRef(onUploadExternalFiles);
  onUploadRef.current = onUploadExternalFiles;

  useEffect(() => {
    if (pane.selectedFiles.size === 0) {
      lastSelectedIndexRef.current = null;
    }
  }, [pane.selectedFiles.size]);

  useEffect(() => () => clearLocalFileDragForPane(pane.id),
    [pane.id, pane.connection?.id, pane.connection?.isLocal, pane.connection?.currentPath]);

  const getSamePaneDragPaths = useCallback((dragged: LocalDragSource[] | null): string[] | null => {
    if (!dragged || dragged.length === 0) return null;
    if (dragged[0]?.side !== side) return null;

    const currentConnectionId = pane.connection?.id;
    const paths = dragged
      .filter((file) => file.sourceConnectionId === currentConnectionId && file.sourcePath)
      .map((file) => joinPath(file.sourcePath!, file.name));

    return paths.length > 0 ? paths : null;
  }, [pane.connection?.id, side]);

  const handlePaneDragOver = useCallback((e: React.DragEvent) => {
    const localSources = getLocalFileDragSources(e.dataTransfer);
    if (localSources && localSources[0]?.side === side) return;

    const hasFiles = hasExternalFileTransfer(e.dataTransfer);

    if (hasFiles) {
      e.preventDefault();
      e.dataTransfer.dropEffect = "copy";
      setIsDragOverPane(true);
      return;
    }

    if (!draggedFilesRef.current || draggedFilesRef.current[0]?.side === side) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
    setIsDragOverPane(true);
  }, [side]);

  const clearDragState = useCallback(() => {
    setIsDragOverPane(false);
    setDragOverEntry(null);
  }, []);

  const handlePaneDragLeave = useCallback((e: React.DragEvent) => {
    const relatedTarget = e.relatedTarget as Node | null;
    if (relatedTarget && paneContainerRef.current?.contains(relatedTarget)) return;
    clearDragState();
  }, [clearDragState]);

  const handlePaneDrop = useCallback(async (e: React.DragEvent) => {
    e.preventDefault();
    e.stopPropagation();
    clearDragState();

    const sources = draggedFilesRef.current ?? takeLocalFileDragSources(e.dataTransfer);
    if (sources && sources.length > 0) {
      if (sources[0]?.side !== side) {
        onReceiveRef.current(sources);
      }
      return;
    }

    if (hasExternalDropData(e.dataTransfer) && onUploadRef.current) {
      await onUploadRef.current(e.dataTransfer);
    }
  }, [clearDragState, side]);

  const handleFileDragStart = useCallback(
    (entry: SftpFileEntry, e: React.DragEvent) => {
      if (entry.name === "..") {
        e.preventDefault();
        return;
      }
      const selectedNames = new Set(selectedFilesRef.current);
      const files = selectedNames.has(entry.name)
        ? sortedFilesRef.current
          .filter((f) => selectedNames.has(f.name))
          .map((f) => ({
            name: f.name,
            isDirectory: isNavigableDirectory(f),
            sourceConnectionId: pane.connection?.id,
            sourcePath: pane.connection?.currentPath,
            side,
          }))
        : [
          {
            name: entry.name,
            isDirectory: isNavigableDirectory(entry),
            sourceConnectionId: pane.connection?.id,
            sourcePath: pane.connection?.currentPath,
            side,
          },
        ];
      startSftpFileDrag({ event: e, paneId: pane.id, connection: pane.connection,
        sources: files, side, onRemoteDrag: onDragStart,
        onError: (message) => toast.error(message, "SFTP"),
      });
    },
    [onDragStart, pane.id, pane.connection, side],
  );

  const handleEntryDragOver = useCallback(
    (entry: SftpFileEntry, e: React.DragEvent) => {
      const sources = draggedFilesRef.current ?? getLocalFileDragSources(e.dataTransfer);
      const samePaneDragPaths = getSamePaneDragPaths(sources);
      if (samePaneDragPaths && isNavigableDirectory(entry) && entry.name !== "..") {
        e.preventDefault();
        e.stopPropagation();
        e.dataTransfer.dropEffect = draggedFilesRef.current ? "move" : localFileDragMoveEffect(e.dataTransfer);
        setDragOverEntry(entry.name);
        return;
      }

      // Handle cross-pane internal drag
      if (sources && sources[0]?.side !== side) {
        if (isNavigableDirectory(entry) && entry.name !== "..") {
          e.preventDefault();
          e.stopPropagation();
          setIsDragOverPane(true);
          setDragOverEntry(entry.name);
        }
        return;
      }
      // Handle external file drag (from OS file explorer)
      const hasFiles = hasExternalFileTransfer(e.dataTransfer);
      if (hasFiles && isNavigableDirectory(entry) && entry.name !== "..") {
        e.preventDefault();
        e.stopPropagation();
        e.dataTransfer.dropEffect = "copy";
        setIsDragOverPane(true);
        setDragOverEntry(entry.name);
      }
    },
    [getSamePaneDragPaths, side],
  );

  const handleEntryDrop = useCallback(
    async (entry: SftpFileEntry, e: React.DragEvent) => {
      // Let a non-directory drop bubble to the pane before consuming a native gesture.
      const sources = draggedFilesRef.current ?? (isNavigableDirectory(entry) && entry.name !== ".."
        ? takeLocalFileDragSources(e.dataTransfer) : null);
      const samePaneDragPaths = getSamePaneDragPaths(sources);
      if (samePaneDragPaths && isNavigableDirectory(entry) && entry.name !== "..") {
        e.preventDefault();
        e.stopPropagation();
        setDragOverEntry(null);
        setIsDragOverPane(false);
        const targetPath = pane.connection?.currentPath
          ? joinPath(pane.connection.currentPath, entry.name)
          : undefined;
        if (targetPath) {
          await onMoveEntriesToPathRef.current(samePaneDragPaths, targetPath);
        }
        return;
      }

      // Handle cross-pane internal drag
      if (sources && sources[0]?.side !== side) {
        if (isNavigableDirectory(entry) && entry.name !== "..") {
          e.preventDefault();
          e.stopPropagation();
          setDragOverEntry(null);
          setIsDragOverPane(false);
          const targetPath = pane.connection?.currentPath
            ? joinPath(pane.connection.currentPath, entry.name)
            : undefined;
          onReceiveRef.current(
            sources.map((file) => ({ ...file, targetPath })),
          );
        }
        return;
      }
      // Handle external file drop on a directory entry
      const hasFiles = hasExternalFileTransfer(e.dataTransfer);
      if (hasFiles && isNavigableDirectory(entry) && entry.name !== "..") {
        e.preventDefault();
        e.stopPropagation();
        setDragOverEntry(null);
        setIsDragOverPane(false);
        if (onUploadRef.current && pane.connection?.currentPath) {
          const targetPath = joinPath(pane.connection.currentPath, entry.name);
          void onUploadRef.current(e.dataTransfer, targetPath);
        }
      }
    },
    [getSamePaneDragPaths, side, pane.connection?.currentPath],
  );

  const handleRowSelect = useCallback(
    (entry: SftpFileEntry, index: number, e: React.MouseEvent) => {
      if (entry.name === "..") return;
      if (e.shiftKey && lastSelectedIndexRef.current !== null) {
        const start = Math.min(lastSelectedIndexRef.current, index);
        const end = Math.max(lastSelectedIndexRef.current, index);
        const selectedFileNames = sortedFilesRef.current
          .slice(start, end + 1)
          .filter((f) => f.name !== "..")
          .map((f) => f.name);
        onRangeSelect(selectedFileNames);
      } else {
        onToggleSelection(entry.name, e.ctrlKey || e.metaKey);
        lastSelectedIndexRef.current = index;
      }
    },
    [onRangeSelect, onToggleSelection],
  );

  const handleRowOpen = useCallback(
    (entry: SftpFileEntry) => {
      onOpenEntry(entry);
    },
    [onOpenEntry],
  );

  const handleRowDragLeave = useCallback(() => {
    setDragOverEntry(null);
  }, []);

  return {
    dragOverEntry,
    isDragOverPane,
    paneContainerRef,
    handlePaneDragOver,
    handlePaneDragLeave,
    handlePaneDrop,
    handleFileDragStart,
    handleEntryDragOver,
    handleEntryDrop,
    handleRowDragLeave,
    clearDragState,
    handleRowSelect,
    handleRowOpen,
  };
};
