import { useMemo } from 'react';
import { AppWindow, Archive, ArrowRight, ArrowUp, ClipboardCopy, Code2, Copy, CopyPlus, Download, Edit2, ExternalLink, FilePlus, Folder, FolderInput, FolderPlus, Pencil, RefreshCw, Shield, Terminal, TerminalSquare, Trash2 } from 'lucide-react';
import { BoundMenuShortcut } from '../ui/BoundMenuShortcut';
import {
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
} from '../ui/context-menu';
import { getParentPath } from '../../application/state/sftp/utils';
import { isKnownBinaryFile } from '../../lib/sftpFileUtils';
import { isExtractableArchive } from '../../domain/sftpArchive';
import { isNavigableDirectory } from './utils';
import type { SftpFileEntry } from '../../types';
import { getSftpTreeUploadSubdirectoryTarget } from './sftpUploadMenu';
import { SftpUploadMenuItems } from './SftpUploadControls';

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type SftpPaneTreeContextMenuProps = Record<string, any>;

/** ".." is the tree's synthetic parent-navigation row, never a real entry. */
export const isSftpTreeParentEntry = (entry: { name: string }): boolean => entry.name === '..';

function downloadRoots(paths: string[], entries: ReadonlyMap<string, SftpFileEntry>) {
  const roots = new Map<string, SftpFileEntry>();
  for (const path of paths) {
    const entry = entries.get(path);
    if (entry && entry.name !== '..') roots.set(path, entry);
  }
  // A selected folder's download already includes its selected descendants.
  return [...roots].filter(([path]) => {
    let parent = getParentPath(path);
    while (parent !== path) {
      if (roots.has(parent)) return false;
      path = parent;
      parent = getParentPath(path);
    }
    return true;
  });
}

export function useSftpPaneTreeContextMenu(props: SftpPaneTreeContextMenuProps) {
  const {
    isPaneFocused, keyboardSelectionContainsTarget, keyboardTargetsEntry,
    contextTarget, pane, toggleExpand, stableOnOpenEntry, stableOnRefresh, getActionPaths, toTransferSources,
    executeMoveAction, uploadFiles, uploadFolder, onInsertPathToTerminal, onCdInTerminal,
    setMoveTargetPaths, setMoveToPath, setMoveToError, setMoveToSuggestions, setMoveToSuggestionIndex,
    setIsMoving, setShowMoveToDialog, tRef, onCopyToOtherPaneRef, onDuplicateEntriesRef, onNavigateToRef, onOpenFileWithSystemDefaultRef, onOpenFileWithRef, onOpenInExternalEditorRef, externalEditorLabel,
    onEditFileRef, onDownloadFileRef, onDownloadFilesRef, entryByPathRef, onExtractArchiveRef, onCreateArchiveRef, onEditPermissionsRef, openDeleteConfirmRef, openRenameDialogRef,
    openNewFolderDialogRef, openNewFileDialogRef,
  } = props;

  return useMemo(() => {
    const target = contextTarget;
    if (!target) {
      if (!pane?.connection) return null;
      const currentPath = pane.connection.currentPath ?? '';
      return (
        <ContextMenuContent>
          <ContextMenuItem onClick={stableOnRefresh}>
            <RefreshCw size={14} className="mr-2" />{tRef.current('sftp.context.refresh')}
          </ContextMenuItem>
          <ContextMenuItem onClick={() => openNewFolderDialogRef.current(currentPath)}>
            <FolderPlus size={14} className="mr-2" />{tRef.current('sftp.newFolder')}
            {isPaneFocused && <BoundMenuShortcut action="sftpNewFolder" />}
          </ContextMenuItem>
          <ContextMenuItem onClick={() => openNewFileDialogRef.current(currentPath)}>
            <FilePlus size={14} className="mr-2" />{tRef.current('sftp.newFile')}
          </ContextMenuItem>
          <SftpUploadMenuItems t={tRef.current} uploadFiles={uploadFiles} uploadFolder={uploadFolder} />
          {onCdInTerminal && currentPath && (
            <>
              <ContextMenuSeparator />
              <ContextMenuItem onClick={() => onCdInTerminal(currentPath)}>
                <Terminal size={14} className="mr-2" />{tRef.current('sftp.context.cdInTerminal')}
              </ContextMenuItem>
            </>
          )}
        </ContextMenuContent>
      );
    }

    const { entry, entryPath } = target;
    const isDir = isNavigableDirectory(entry);
    const isLocal = pane.connection?.isLocal;
    // The synthetic ".." row navigates to the parent directory; it is not a
    // real entry, so duplicating it would target an ancestor (e.g. "/") and
    // could recurse into its own output.
    const isParentEntry = isSftpTreeParentEntry(entry);

    const createDirectory = isDir ? entryPath : getParentPath(entryPath);
    const uploadSubdirTarget = getSftpTreeUploadSubdirectoryTarget(
      entry,
      entryPath,
      pane.connection?.currentPath,
    );

    const handleOpen = () => {
      if (isDir) void toggleExpand(entry, entryPath);
      else stableOnOpenEntry(entry, entryPath);
    };

    const handleDownload = () => {
      const paths = getActionPaths(entryPath);
      if (!isLocal && paths.length > 1 && onDownloadFilesRef?.current) {
        const roots = downloadRoots(paths, entryByPathRef.current);
        if (roots.length) onDownloadFilesRef.current(roots.map(([, item]) => item), roots.map(([path]) => path));
      } else {
        onDownloadFileRef.current?.(entry, entryPath);
      }
    };

    const handleCopyToOtherPane = () => {
      const paths = getActionPaths(entryPath);
      const files = toTransferSources(paths);
      if (files.length === 0) {
        files.push({
          name: entry.name,
          isDirectory: isDir,
          sourceConnectionId: pane.connection?.id,
          sourcePath: getParentPath(entryPath),
        });
      }
      onCopyToOtherPaneRef.current(files);
    };

    const handleDuplicate = () => {
      if (!onDuplicateEntriesRef.current || isParentEntry) return;
      const paths = getActionPaths(entryPath);
      const files = toTransferSources(paths);
      if (files.length === 0) {
        files.push({
          name: entry.name,
          isDirectory: isDir,
          sourceConnectionId: pane.connection?.id,
          sourcePath: getParentPath(entryPath),
        });
      }
      onDuplicateEntriesRef.current(files);
    };

    const handleDelete = () => {
      openDeleteConfirmRef.current(getActionPaths(entryPath));
    };

    return (
      <ContextMenuContent>
        <ContextMenuItem onClick={handleOpen}>
          {isDir
            ? <><Folder size={14} className="mr-2" />{tRef.current('sftp.context.open')}</>
            : <><ExternalLink size={14} className="mr-2" />{tRef.current('sftp.context.open')}</>}
          {keyboardTargetsEntry && <BoundMenuShortcut action="sftpOpen" whenDisabled="Enter" />}
        </ContextMenuItem>
        {isDir && (
          <ContextMenuItem onClick={() => onNavigateToRef.current(entryPath)}>
            <ArrowRight size={14} className="mr-2" />{tRef.current('sftp.context.navigateTo')}
            {keyboardTargetsEntry && <BoundMenuShortcut action="sftpNavigateTo" />}
          </ContextMenuItem>
        )}
        {!isLocal && !isParentEntry && onOpenInExternalEditorRef?.current && (
          <ContextMenuItem onClick={() => onOpenInExternalEditorRef.current?.(entry, entryPath)}>
            <Code2 size={14} className="mr-2" />
            {tRef.current('sftp.context.openInExternalEditor', { editor: externalEditorLabel || 'Zed' })}
          </ContextMenuItem>
        )}
        {!isDir && onOpenFileWithSystemDefaultRef.current && (
          <ContextMenuItem onClick={() => onOpenFileWithSystemDefaultRef.current?.(entry, entryPath)}>
            <AppWindow size={14} className="mr-2" />{tRef.current('sftp.context.openWithDefault')}
          </ContextMenuItem>
        )}
        {!isDir && onOpenFileWithRef.current && (
          <ContextMenuItem onClick={() => onOpenFileWithRef.current?.(entry, entryPath)}>
            <ExternalLink size={14} className="mr-2" />{tRef.current('sftp.context.openWith')}
          </ContextMenuItem>
        )}
        {!isDir && !isKnownBinaryFile(entry.name) && onEditFileRef.current && (
          <ContextMenuItem onClick={() => onEditFileRef.current?.(entry, entryPath)}>
            <Edit2 size={14} className="mr-2" />{tRef.current('sftp.context.edit')}
          </ContextMenuItem>
        )}
        {onDownloadFileRef.current && entry.name !== '..' && (!isDir || !isLocal) && (
          <ContextMenuItem onClick={handleDownload}>
            <Download size={14} className="mr-2" />{tRef.current('sftp.context.download')}
          </ContextMenuItem>
        )}
        {!isDir && onExtractArchiveRef.current && isExtractableArchive(entry.name) && (
          <ContextMenuItem onClick={() => onExtractArchiveRef.current?.(entry, entryPath)}>
            <Archive size={14} className="mr-2" />{tRef.current('sftp.context.extract')}
          </ContextMenuItem>
        )}
        {!isLocal && entry.name !== '..' && onCreateArchiveRef?.current && (
          <ContextMenuItem onClick={() => onCreateArchiveRef.current?.(getActionPaths(entryPath))}>
            <Archive size={14} className="mr-2" />{tRef.current('sftp.archive.action')}
          </ContextMenuItem>
        )}
        <ContextMenuSeparator />
        <ContextMenuItem onClick={handleCopyToOtherPane}>
          <Copy size={14} className="mr-2" />{tRef.current('sftp.context.copyToOtherPane')}
        </ContextMenuItem>
        {onDuplicateEntriesRef.current && !isParentEntry && (
          <ContextMenuItem onClick={handleDuplicate}>
            <CopyPlus size={14} className="mr-2" />{tRef.current('sftp.context.duplicate')}
          </ContextMenuItem>
        )}
        <ContextMenuItem onClick={() => navigator.clipboard.writeText(entryPath)}>
          <ClipboardCopy size={14} className="mr-2" />{tRef.current('sftp.context.copyPath')}
        </ContextMenuItem>
        {onInsertPathToTerminal && !isParentEntry && (
          <ContextMenuItem onClick={() => onInsertPathToTerminal(entryPath)}>
            <TerminalSquare size={14} className="mr-2" />{tRef.current('sftp.context.insertPathToTerminal')}
          </ContextMenuItem>
        )}
        {onCdInTerminal && isDir && !isParentEntry && (
          <ContextMenuItem onClick={() => onCdInTerminal(entryPath)}>
            <Terminal size={14} className="mr-2" />{tRef.current('sftp.context.cdInTerminal')}
          </ContextMenuItem>
        )}
        <ContextMenuSeparator />
        {(() => {
          const sourceParent = getParentPath(entryPath);
          const targetParent = getParentPath(sourceParent);
          if (sourceParent === targetParent) return null;

          return (
          <ContextMenuItem onClick={() => {
            const paths = getActionPaths(entryPath);
            void executeMoveAction(paths, targetParent);
          }}>
            <ArrowUp size={14} className="mr-2" />{tRef.current('sftp.context.moveToParent')}
          </ContextMenuItem>
          );
        })()}
        <ContextMenuItem onClick={() => {
          setMoveTargetPaths(getActionPaths(entryPath));
          setMoveToPath('');
          setMoveToError(null);
          setMoveToSuggestions([]);
          setMoveToSuggestionIndex(-1);
          setIsMoving(false);
          setShowMoveToDialog(true);
        }}>
          <FolderInput size={14} className="mr-2" />{tRef.current('sftp.context.moveTo')}
        </ContextMenuItem>
        <ContextMenuItem onClick={() => openRenameDialogRef.current(entryPath)}>
          <Pencil size={14} className="mr-2" />{tRef.current('common.rename')}
          {keyboardTargetsEntry && <BoundMenuShortcut action="sftpRename" />}
        </ContextMenuItem>
        {onEditPermissionsRef.current && !isLocal && (
          <ContextMenuItem onClick={() => onEditPermissionsRef.current?.(entry, entryPath)}>
            <Shield size={14} className="mr-2" />{tRef.current('sftp.context.permissions')}
          </ContextMenuItem>
        )}
        <ContextMenuItem
          className="text-destructive"
          onClick={handleDelete}
        >
          <Trash2 size={14} className="mr-2" />{tRef.current('action.delete')}
          {keyboardSelectionContainsTarget && <BoundMenuShortcut action="sftpDelete" />}
        </ContextMenuItem>
        <ContextMenuSeparator />
        <ContextMenuItem onClick={stableOnRefresh}>
          <RefreshCw size={14} className="mr-2" />{tRef.current('common.refresh')}
        </ContextMenuItem>
        <ContextMenuItem onClick={() => openNewFolderDialogRef.current(createDirectory)}>
          <FolderPlus size={14} className="mr-2" />{tRef.current('sftp.newFolder')}
          {isPaneFocused && createDirectory === pane.connection?.currentPath && <BoundMenuShortcut action="sftpNewFolder" />}
        </ContextMenuItem>
        <ContextMenuItem onClick={() => openNewFileDialogRef.current(createDirectory)}>
          <FilePlus size={14} className="mr-2" />{tRef.current('sftp.newFile')}
        </ContextMenuItem>
        <SftpUploadMenuItems
          t={tRef.current}
          uploadFiles={uploadFiles}
          uploadFolder={uploadFolder}
          target={uploadSubdirTarget}
        />
      </ContextMenuContent>
    );
  }, [
    isPaneFocused,
    keyboardSelectionContainsTarget,
    keyboardTargetsEntry,
    contextTarget,
    pane.connection,
    toggleExpand,
    stableOnOpenEntry,
    stableOnRefresh,
    getActionPaths,
    toTransferSources,
    executeMoveAction,
    uploadFiles,
    uploadFolder,
    onInsertPathToTerminal,
    onCdInTerminal,
    onCopyToOtherPaneRef,
    onDuplicateEntriesRef,
    onDownloadFileRef,
    onDownloadFilesRef,
    entryByPathRef,
    onExtractArchiveRef,
    onCreateArchiveRef,
    onEditFileRef,
    onEditPermissionsRef,
    onNavigateToRef,
    onOpenFileWithSystemDefaultRef,
    onOpenFileWithRef,
    onOpenInExternalEditorRef,
    externalEditorLabel,
    openDeleteConfirmRef,
    openNewFileDialogRef,
    openNewFolderDialogRef,
    openRenameDialogRef,
    setIsMoving,
    setMoveTargetPaths,
    setMoveToError,
    setMoveToPath,
    setMoveToSuggestionIndex,
    setMoveToSuggestions,
    setShowMoveToDialog,
    tRef,
  ]);
}
