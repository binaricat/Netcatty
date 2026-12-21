import React, { useState } from 'react';
import {
    AlertTriangle,
    Archive,
    Info,
    Lock,
    RotateCcw,
    SlidersHorizontal,
    Download,
    FolderOpen,
    Loader2,
    RefreshCw,
    Trash2,
} from 'lucide-react';
import { useLocalVaultBackups } from '../../application/state/useLocalVaultBackups';
import {
    LocalVaultBackupBusyError,
    MAX_LOCAL_VAULT_BACKUP_MAX_COUNT,
    MIN_LOCAL_VAULT_BACKUP_MAX_COUNT,
    withRestoreBarrier,
} from '../../application/localVaultBackups';
import { useI18n } from '../../application/i18n/I18nProvider';


import { type SyncPayload } from '../../domain/sync';
import { cn } from '../../lib/utils';
import { Button } from '../ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '../ui/dialog';
import { Input } from '../ui/input';
import { ConfirmDialog } from '../ui/confirm-dialog';
import { toast } from '../ui/toast';

// ============================================================================
interface LocalBackupsPanelProps {
    inDialog?: boolean;
    onApplyPayload: (payload: SyncPayload) => void | Promise<void>;
    /**
     * When true, the panel hides the Restore button entirely — e.g. while the
     * master key has not been configured yet, a restore would land credentials
     * on disk in plaintext (I3). Listing is still allowed so users can see that
     * their history exists.
     */
    restoreDisabledReason?: 'no-master-key' | null;
}

export const LocalBackupsPanel: React.FC<LocalBackupsPanelProps> = ({
    onApplyPayload,
    inDialog = false,
    restoreDisabledReason = null,
}) => {
    const { t, resolvedLocale } = useI18n();
    const {
        backups,
        isLoading,
        maxBackups,
        encryptionAvailable,
        refreshBackups,
        clearBackups,
        readBackup,
        setMaxBackups,
        openBackupDirectory,
    } = useLocalVaultBackups();
    const [showClearDialog, setShowClearDialog] = useState(false);
    const [isClearing, setIsClearing] = useState(false);
    const [editing, setEditing] = useState(false);
    const [maxBackupsInput, setMaxBackupsInput] = useState(String(maxBackups));
    const [isSavingMaxBackups, setIsSavingMaxBackups] = useState(false);
    const [restoringBackupId, setRestoringBackupId] = useState<string | null>(null);
    // Backup chosen in the list but not yet confirmed. A two-step flow keeps
    // users from wiping their vault with a single accidental click (I2).
    const [pendingRestoreBackup, setPendingRestoreBackup] = useState<
        (typeof backups)[number] | null
    >(null);

    const descriptionId = React.useId();
    const titleRef = React.useRef<HTMLHeadingElement>(null);
    const editRef = React.useRef<HTMLButtonElement>(null);
    const inputRef = React.useRef<HTMLInputElement>(null);
    const listRef = React.useRef<HTMLDivElement>(null);
    const scrollOffset = React.useRef<number | null>(null);

    const editRetention = () => {
        if (inDialog) scrollOffset.current = listRef.current?.scrollTop ?? 0;
        setMaxBackupsInput(String(maxBackups));
        setEditing(true);
    };

    const closeEditor = () => setEditing(false);

    const formatTimestamp = (timestamp: number) =>
        new Date(timestamp).toLocaleString(resolvedLocale || undefined, {
            year: 'numeric', month: '2-digit', day: '2-digit',
            hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false,
        });

    const getReasonLabel = (reason: 'app_version_change' | 'before_restore') =>
        reason === 'app_version_change'
            ? t('cloudSync.localBackups.reason.appVersionChange')
            : t('cloudSync.localBackups.reason.beforeRestore');

    const handleSaveMaxBackups = async () => {
        // Validate BEFORE calling setMaxBackups, which hands off to the
        // renderer's `sanitizeLocalVaultBackupMaxCount` clamp. Two failure
        // modes must be surfaced rather than silently clamped, because
        // both produce a misleading "saved" toast:
        //
        //   1. Empty / non-numeric input — `Number("")` coerces to 0 and
        //      sanitize clamps to the default (20). A user who meant to
        //      clear the field then re-type would see their retention
        //      silently reset to 20 with a success message.
        //
        //   2. Out-of-range input (e.g. 500) — sanitize clamps to 100 and
        //      still reports success, but the visible error string says
        //      "between 1 and 100", so the user has no idea their value
        //      was changed. Reject explicitly instead.
        //
        // The 1..MAX range check mirrors the main-process `sanitizeMaxCount`
        // in vaultBackupBridge.cjs so renderer and bridge agree.
        const parsed = Number(maxBackupsInput);
        const inRange =
            Number.isInteger(parsed) &&
            parsed >= MIN_LOCAL_VAULT_BACKUP_MAX_COUNT &&
            parsed <= MAX_LOCAL_VAULT_BACKUP_MAX_COUNT;
        if (!inRange || maxBackupsInput.trim() === '') {
            toast.error(
                t('cloudSync.localBackups.maxInvalid'),
                t('sync.toast.errorTitle'),
            );
            return;
        }
        setIsSavingMaxBackups(true);
        try {
            const next = await setMaxBackups(parsed);
            closeEditor();
            toast.success(t('cloudSync.localBackups.maxSaved', { count: String(next) }));
        } catch (error) {
            toast.error(
                error instanceof Error ? error.message : t('common.unknownError'),
                t('sync.toast.errorTitle'),
            );
        } finally {
            setIsSavingMaxBackups(false);
        }
    };

    const handleOpenBackupDirectory = async () => {
        try {
            await openBackupDirectory();
        } catch (error) {
            toast.error(
                error instanceof Error ? error.message : t('common.unknownError'),
                t('sync.toast.errorTitle'),
            );
        }
    };

    const performRestore = async (backupId: string) => {
        setRestoringBackupId(backupId);
        try {
            // Hold the cross-window restore barrier around both the load
            // and the apply so another window's auto-sync cannot push a
            // pre-restore snapshot concurrently. See `withRestoreBarrier`
            // in application/localVaultBackups.ts for the read-side in
            // useAutoSync.
            //
            // In-memory React state refresh is implicit: `onApplyPayload`
            // (supplied by the hosting screen) routes through
            // `applySyncPayload` → `importDataFromString` → store writes
            // → the hook-store listeners in `useVaultState` /
            // `useCustomThemes` / etc. We do NOT explicitly re-pull host
            // lists here because a future refactor that decouples those
            // stores from the apply path would silently break the UI
            // refresh in a way that's only visible after a manual
            // restart. Any change to that chain must either preserve
            // store-listener notification OR add an explicit
            // `rehydrateAllFromStorage` call here — do not assume
            // restore is "just" a payload swap.
            await withRestoreBarrier(async () => {
                const detail = await readBackup(backupId);
                if (!detail) {
                    throw new Error(t('cloudSync.localBackups.restoreMissing'));
                }
                await Promise.resolve(onApplyPayload(detail.payload));
            });
            await refreshBackups();
            toast.success(t('cloudSync.localBackups.restoreSuccess'));
        } catch (error) {
            toast.error(
                error instanceof Error && error.message.includes('VAULT_BACKUP_DECRYPT_FAILED')
                    ? t('cloudSync.localBackups.decryptFailed')
                    : error instanceof Error ? error.message : t('common.unknownError'),
                t('cloudSync.localBackups.restoreFailedTitle'),
            );
        } finally {
            setRestoringBackupId(null);
        }
    };

    const performClear = async () => {
        if (isClearing) return;
        setIsClearing(true);
        try {
            await clearBackups();
            setShowClearDialog(false);
            toast.success(t('cloudSync.localBackups.clearSuccess'));
        } catch (error) {
            toast.error(t(error instanceof LocalVaultBackupBusyError
                ? 'cloudSync.localBackups.clearBusy'
                : 'cloudSync.localBackups.clearFailed'), t('sync.toast.errorTitle'));
        } finally {
            setIsClearing(false);
        }
    };

    const restoreAllowed = restoreDisabledReason === null && encryptionAvailable === true;

    const populated = backups.length > 0;
    const retentionTitle = t('cloudSync.localBackups.retentionTitle');
    const historyTitle = t('cloudSync.localBackups.title');
    const editor = (
        <DialogContent
            className="w-[calc(100vw-2rem)] max-w-[400px]"
            overlayClassName="bg-black/30"
            aria-describedby={descriptionId}
            hideCloseButton={isSavingMaxBackups}
            onOpenAutoFocus={event => {
                event.preventDefault();
                inputRef.current?.select();
            }}
        >
            <DialogHeader className="pr-6">
                <DialogTitle>{retentionTitle}</DialogTitle>
                <DialogDescription>
                    <span id={descriptionId}>{t('cloudSync.localBackups.retentionDesc')}</span>
                </DialogDescription>
            </DialogHeader>
            <form className="space-y-5" noValidate onSubmit={event => {
                event.preventDefault();
                if (!isSavingMaxBackups) void handleSaveMaxBackups();
            }}>
                <div className="flex items-center gap-3">
                    <Input ref={inputRef} aria-label={retentionTitle} type="number"
                        min={MIN_LOCAL_VAULT_BACKUP_MAX_COUNT} max={MAX_LOCAL_VAULT_BACKUP_MAX_COUNT}
                        step={1} value={maxBackupsInput} disabled={isSavingMaxBackups}
                        onChange={event => setMaxBackupsInput(event.target.value)} />
                    <span className="shrink-0 text-xs tabular-nums text-muted-foreground">
                        {MIN_LOCAL_VAULT_BACKUP_MAX_COUNT} – {MAX_LOCAL_VAULT_BACKUP_MAX_COUNT}
                    </span>
                </div>
                <DialogFooter>
                    <Button type="button" variant="outline" disabled={isSavingMaxBackups} onClick={closeEditor}>
                        {t('common.cancel')}
                    </Button>
                    <Button type="submit" disabled={isSavingMaxBackups}>
                        {isSavingMaxBackups && <Loader2 size={14} className="animate-spin" />}
                        {t('common.save')}
                    </Button>
                </DialogFooter>
            </form>
        </DialogContent>
    );

    const retentionDialog = (
        <Dialog open={editing} onOpenChange={open => { if (!open && !isSavingMaxBackups) closeEditor(); }}>
            {editor}
        </Dialog>
    );
    if (inDialog && editing) return retentionDialog;

    const controls = (
        <div className="flex shrink-0 flex-wrap items-center gap-1 border-t pt-3 text-muted-foreground">
            {populated && (
                <>
                    <Button variant="ghost" size="icon" title={t('cloudSync.localBackups.clear')}
                        onClick={() => setShowClearDialog(true)}
                        disabled={isLoading || isClearing || isSavingMaxBackups || restoringBackupId !== null}
                        className="size-8 hover:bg-destructive/10 hover:text-destructive">
                        <Trash2 size={15} />
                        <span className="sr-only">{t('cloudSync.localBackups.clear')}</span>
                    </Button>
                    <div className="mx-1 h-4 border-l" />
                </>
            )}
            <Button variant="ghost" size="sm" onClick={() => void handleOpenBackupDirectory()} className="gap-1.5 text-[13px]">
                <FolderOpen size={15} />
                {t('settings.system.openFolder')}
            </Button>
            <div className="flex-1" />
            <Button ref={editRef} variant="ghost" size="sm" className="gap-1.5 text-[13px]"
                onClick={editRetention} disabled={isClearing || restoringBackupId !== null}>
                <SlidersHorizontal size={15} />
                {retentionTitle}
            </Button>
            <Button variant="ghost" size="icon" className="size-8" title={t('settings.system.refresh')}
                onClick={() => void refreshBackups()} disabled={isLoading || isClearing}>
                <RefreshCw size={15} className={cn(isLoading && 'animate-spin')} />
                <span className="sr-only">{t('settings.system.refresh')}</span>
            </Button>
        </div>
    );

    const list = (
        <div ref={listRef} className={cn('space-y-3.5', inDialog && 'min-h-0 overflow-y-auto overscroll-contain')}>
            {encryptionAvailable === false && (
                <div className="space-y-1">
                    <div className="flex items-center gap-2 text-xs font-medium text-amber-700 dark:text-amber-400">
                        <AlertTriangle size={14} />
                        {t('cloudSync.localBackups.unavailableTitle')}
                    </div>
                    <div className="text-xs text-muted-foreground">{t('cloudSync.localBackups.unavailableDesc')}</div>
                </div>
            )}
            {populated ? (
                <ul className="divide-y divide-border/60 rounded-xl border border-border/75 bg-card px-4">
                    {backups.map(backup => (
                        <li key={backup.id} className="flex items-center gap-3 py-[13px]">
                            <div className="flex size-[34px] shrink-0 items-center justify-center rounded-[10px] bg-primary/10 text-primary">
                                {backup.reason === 'before_restore' ? <RotateCcw size={17} /> : <Archive size={17} />}
                            </div>
                            <div className="min-w-0 flex-1 space-y-1">
                                <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                                    <time className="text-sm font-medium tabular-nums">{formatTimestamp(backup.createdAt)}</time>
                                    <span className="rounded-[5px] bg-muted px-1.5 text-[11px] leading-[18px] text-muted-foreground">
                                        {getReasonLabel(backup.reason)}
                                    </span>
                                    {backup.syncDataVersion && <span className="text-xs text-muted-foreground">v{backup.syncDataVersion}</span>}
                                    {backup.sourceAppVersion && backup.targetAppVersion && (
                                        <span className="text-xs text-muted-foreground">
                                            {t('cloudSync.localBackups.versionChange', { from: backup.sourceAppVersion, to: backup.targetAppVersion })}
                                        </span>
                                    )}
                                </div>
                                <div className="flex flex-wrap items-center gap-x-1.5 text-xs leading-[17px] text-muted-foreground">
                                    <span>
                                        {t('cloudSync.localBackups.counts', {
                                            hosts: String(backup.preview.hostCount),
                                            keys: String(backup.preview.keyCount),
                                            snippets: String(backup.preview.snippetCount),
                                            notes: String(backup.preview.noteCount ?? 0),
                                        })}
                                    </span>
                                    {(backup.preview.aiSessionCount || backup.preview.settingCount) ? (
                                        <>
                                            <span aria-hidden="true">·</span>
                                            <span>
                                                {t('cloudSync.localBackups.aiCounts', {
                                                    sessions: String(backup.preview.aiSessionCount ?? 0),
                                                    settings: String(backup.preview.settingCount ?? 0),
                                                })}
                                            </span>
                                        </>
                                    ) : null}
                                </div>
                            </div>
                            {restoreAllowed && (
                                <Button size="sm" variant="outline" className="gap-1.5"
                                    onClick={() => setPendingRestoreBackup(backup)}
                                    disabled={restoringBackupId !== null || isClearing}>
                                    {restoringBackupId === backup.id ? <Loader2 size={14} className="animate-spin" /> : <RotateCcw size={14} />}
                                    {t('cloudSync.localBackups.restore')}
                                </Button>
                            )}
                        </li>
                    ))}
                </ul>
            ) : (
                <div className="flex flex-col items-center gap-3.5 py-[34px] text-sm font-medium">
                    <div className="flex size-[52px] items-center justify-center rounded-full bg-primary/10 text-primary">
                        {isLoading ? <Loader2 size={24} className="animate-spin" /> : <Archive size={24} />}
                    </div>
                    {!isLoading && t('cloudSync.localBackups.empty')}
                </div>
            )}
        </div>
    );

    const warning = populated && (
        <p className="flex shrink-0 items-start gap-2 text-xs leading-[17px] text-muted-foreground">
            <Info size={14} className="mt-0.5 shrink-0" />
            {t('cloudSync.localBackups.folderWarning')}
        </p>
    );

    const confirmations = (
        <>
            <ConfirmDialog
                open={showClearDialog}
                title={t('cloudSync.localBackups.clearConfirmTitle')}
                message={t('cloudSync.localBackups.clearConfirmDesc')}
                confirmLabel={t('cloudSync.localBackups.clear')}
                busy={isClearing}
                destructive
                onOpenChange={(open) => { if (!isClearing) setShowClearDialog(open); }}
                onConfirm={() => void performClear()}
            />

            {/* Restore confirmation dialog (I2). Keeps the destructive action
                gated behind an explicit second click, mirroring the clear-local
                dialog elsewhere in this screen. */}
            <Dialog
                open={pendingRestoreBackup !== null}
                onOpenChange={(open) => {
                    if (!open) setPendingRestoreBackup(null);
                }}
            >
                <DialogContent className="sm:max-w-[440px] z-[70]">
                    <DialogHeader>
                        <DialogTitle className="flex items-center gap-2 text-destructive">
                            <AlertTriangle size={20} />
                            {t('cloudSync.localBackups.restoreConfirmTitle')}
                        </DialogTitle>
                        <DialogDescription>
                            {t('cloudSync.localBackups.restoreConfirmDesc')}
                        </DialogDescription>
                    </DialogHeader>
                    {pendingRestoreBackup && (
                        <div className="rounded-lg border border-border/60 bg-muted/30 p-3 text-xs space-y-1">
                            <div className="font-medium">
                                {pendingRestoreBackup.syncDataVersion
                                    ? `v${pendingRestoreBackup.syncDataVersion}`
                                    : formatTimestamp(pendingRestoreBackup.createdAt)}
                            </div>
                            <div className="text-muted-foreground flex items-center gap-1 flex-wrap">
                                <span>{getReasonLabel(pendingRestoreBackup.reason)}</span>
                                {pendingRestoreBackup.syncDataVersion && (
                                    <>
                                        <span aria-hidden="true">·</span>
                                        <span>{formatTimestamp(pendingRestoreBackup.createdAt)}</span>
                                    </>
                                )}
                                {pendingRestoreBackup.sourceAppVersion && pendingRestoreBackup.targetAppVersion && (
                                    <>
                                        <span aria-hidden="true">·</span>
                                        <span>
                                            {t('cloudSync.localBackups.versionChange', {
                                                from: pendingRestoreBackup.sourceAppVersion,
                                                to: pendingRestoreBackup.targetAppVersion,
                                            })}
                                        </span>
                                    </>
                                )}
                            </div>
                            <div className="text-muted-foreground flex flex-wrap items-center gap-x-1.5">
                                <span>
                                    {t('cloudSync.localBackups.counts', {
                                        hosts: String(pendingRestoreBackup.preview.hostCount),
                                        keys: String(pendingRestoreBackup.preview.keyCount),
                                        snippets: String(pendingRestoreBackup.preview.snippetCount),
                                        notes: String(pendingRestoreBackup.preview.noteCount ?? 0),
                                    })}
                                </span>
                                {(pendingRestoreBackup.preview.aiSessionCount || pendingRestoreBackup.preview.settingCount) ? (
                                    <>
                                        <span aria-hidden="true">·</span>
                                        <span>
                                            {t('cloudSync.localBackups.aiCounts', {
                                                sessions: String(pendingRestoreBackup.preview.aiSessionCount ?? 0),
                                                settings: String(pendingRestoreBackup.preview.settingCount ?? 0),
                                            })}
                                        </span>
                                    </>
                                ) : null}
                            </div>
                        </div>
                    )}
                    <DialogFooter className="gap-2 sm:gap-0">
                        <Button
                            variant="outline"
                            onClick={() => setPendingRestoreBackup(null)}
                            disabled={restoringBackupId !== null || isClearing}
                        >
                            {t('cloudSync.localBackups.restoreConfirmCancel')}
                        </Button>
                        <Button
                            variant="destructive"
                            onClick={async () => {
                                const target = pendingRestoreBackup;
                                if (!target) return;
                                setPendingRestoreBackup(null);
                                await performRestore(target.id);
                            }}
                            disabled={restoringBackupId !== null || isClearing}
                            className="gap-2"
                        >
                            {restoringBackupId !== null ? (
                                <Loader2 size={14} className="animate-spin" />
                            ) : (
                                <Download size={14} />
                            )}
                            {t('cloudSync.localBackups.restoreConfirmButton')}
                        </Button>
                    </DialogFooter>
                </DialogContent>
            </Dialog>
        </>
    );

    if (inDialog) {
        return (
            <DialogContent
                key="history"
                className="flex max-h-[85vh] w-[calc(100vw-2rem)] max-w-[640px] flex-col overflow-hidden pb-4"
                overlayClassName="bg-black/30"
                aria-describedby={descriptionId}
                onOpenAutoFocus={event => {
                    event.preventDefault();
                    if (scrollOffset.current !== null && listRef.current) {
                        listRef.current.scrollTop = scrollOffset.current;
                        scrollOffset.current = null;
                        editRef.current?.focus({ preventScroll: true });
                    } else {
                        titleRef.current?.focus();
                    }
                }}
            >
                <DialogHeader className="shrink-0 pr-7">
                    <DialogTitle ref={titleRef} tabIndex={-1} className="outline-none">
                        {historyTitle}
                        {populated && <span className="ml-2 text-base font-normal text-muted-foreground">({backups.length})</span>}
                    </DialogTitle>
                    <DialogDescription>
                        {populated && restoreDisabledReason !== null ? (
                            <span id={descriptionId} className="flex items-start gap-2 text-xs leading-[17px]">
                                <Lock size={14} className="mt-0.5 shrink-0" />
                                <span className="sr-only">{t('cloudSync.localBackups.lockedTitle')}</span>
                                {t('cloudSync.localBackups.lockedDesc')}
                            </span>
                        ) : (
                            <span id={descriptionId}>{t('cloudSync.localBackups.desc')}</span>
                        )}
                    </DialogDescription>
                </DialogHeader>
                {list}
                {warning}
                {controls}
                {confirmations}
            </DialogContent>
        );
    }
    return (
        <div className="space-y-3.5 rounded-lg border bg-card p-4">
            <div>
                <div className="text-sm font-medium">{historyTitle}</div>
                <div className="mt-1 text-xs text-muted-foreground">{t('cloudSync.localBackups.desc')}</div>
            </div>
            {list}
            {warning}
            {controls}
            {retentionDialog}
            {confirmations}
        </div>
    );
};
