/**
 * Port Forwarding Rule Card
 * Displays a single port forwarding rule in grid or list view
 */
import { Copy,Loader2,Pencil,Play,Square,Trash2 } from 'lucide-react';
import React from 'react';
import { useI18n } from '../../application/i18n/I18nProvider';
import { Host, PortForwardingRule } from '../../domain/models';
import { cn } from '../../lib/utils';
import { Button } from '../ui/button';
import { ContextMenu,ContextMenuContent,ContextMenuItem,ContextMenuSeparator,ContextMenuTrigger } from '../ui/context-menu';
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from '../ui/tooltip';
import { vaultEntityIconClass } from '../vault/VaultEntityIcon';
import { buildRuleSummary,getStatusColor,getTypeColor } from './utils';

export type ViewMode = 'grid' | 'list';

export interface RuleCardProps {
    rule: PortForwardingRule;
    host?: Host; // The relay host for this rule (for tooltip display)
    viewMode: ViewMode;
    checked?: boolean;
    onCheck?: () => void;
    groupName?: string;
    isSelected: boolean;
    isPending: boolean;
    canStop: boolean;
    reorderProps?: React.HTMLAttributes<HTMLDivElement>;
    onSelect: () => void;
    onEdit: () => void;
    onDuplicate: () => void;
    onDelete: () => void;
    onStart: () => void;
    onStop: () => void;
}

export const RuleCard: React.FC<RuleCardProps> = ({
    rule,
    host,
    viewMode,
    checked,
    onCheck,
    groupName,
    isSelected,
    isPending,
    canStop,
    reorderProps,
    onSelect,
    onEdit,
    onDuplicate,
    onDelete,
    onStart,
    onStop,
}) => {
    const { t } = useI18n();
    const badges = [...(groupName ? [groupName] : []), ...(rule.tags ?? [])];
    const isActive = rule.status === 'active';
    const isStoppable = canStop || rule.status === 'active' || rule.status === 'connecting';
    // unknown/stale means we cannot trust inactive — do not offer Start until
    // an authoritative snapshot confirms there is no runtime.
    const isStartable = !isStoppable && (rule.status === 'inactive' || rule.status === 'error');

    return (
        <ContextMenu>
            <ContextMenuTrigger>
                <div
                    {...reorderProps}
                    className={cn(
                        reorderProps && "vault-drop-indicator-row",
                        "group cursor-pointer",
                        viewMode === 'grid'
                            ? "soft-card elevate rounded-xl min-h-[76px] px-3 py-2.5"
                            : "min-h-14 px-3 py-2 hover:bg-secondary/60 rounded-lg transition-colors",
                        isSelected && "ring-2 ring-primary",
                        checked && "bg-primary/5 ring-1 ring-primary/60",
                        reorderProps?.className,
                    )}
                    onClick={onSelect}
                >
                    <div className="flex items-center gap-2.5 h-full">
                        {onCheck && <input type="checkbox" checked={checked} aria-label={t("pf.manage.select") + " " + rule.label}
                            onClick={event => event.stopPropagation()} onChange={onCheck}
                            className="h-3.5 w-3.5 shrink-0 accent-primary"/>}
                        <div className={cn(
                            vaultEntityIconClass,
                            "h-9 w-9 text-sm font-bold transition-colors",
                            getTypeColor(rule.type, isActive)
                        )}>
                            {rule.type[0].toUpperCase()}
                        </div>
                        <div className="flex-1 min-w-0">
                            <div className="flex items-center gap-2">
                                <span className="text-sm font-semibold truncate">{rule.label}</span>
                                {(rule.status === 'error' || rule.status === 'connecting') && rule.error ? (
                                    <Tooltip>
                                        <TooltipTrigger asChild>
                                            <span
                                                className={cn(
                                                    "h-2 w-2 rounded-full flex-shrink-0 cursor-default",
                                                    getStatusColor(rule.status)
                                                )}
                                            />
                                        </TooltipTrigger>
                                        <TooltipContent>{rule.error}</TooltipContent>
                                    </Tooltip>
                                ) : (
                                    <span
                                        className={cn(
                                            "h-2 w-2 rounded-full flex-shrink-0",
                                            getStatusColor(rule.status)
                                        )}
                                    />
                                )}
                            </div>
                            <div className="flex items-center gap-2 text-[11px] text-muted-foreground">
                                <TooltipProvider delayDuration={300}>
                                    <Tooltip>
                                        <TooltipTrigger asChild>
                                            <span className="flex min-w-0 cursor-default items-center gap-1 tabular-nums" aria-label={buildRuleSummary(t, rule)}>
                                                {rule.type === "dynamic" && <span>SOCKS</span>}
                                                <span className="truncate">{rule.bindAddress}</span>
                                                <span className="-ml-1 shrink-0 font-medium text-foreground/85">:{rule.localPort}</span>
                                                {rule.type !== "dynamic" && <>
                                                    <span className="shrink-0">&rarr;</span>
                                                    <span className="truncate">{rule.remoteHost}</span>
                                                    <span className="-ml-1 shrink-0 font-medium text-foreground/85">:{rule.remotePort}</span>
                                                </>}
                                            </span>
                                        </TooltipTrigger>
                                        <TooltipContent side="bottom" align="start" className="max-w-xs">
                                            <div className="space-y-1 text-xs">
                                                <div>{buildRuleSummary(t, rule)}</div>
                                                {host ? (
                                                    <>
                                                        <div className="font-medium">{t('pf.tooltip.relayHost')}</div>
                                                        <div>{t('pf.tooltip.hostLabel')}: {host.label}</div>
                                                        <div>{t('pf.tooltip.hostAddress')}: {host.username}@{host.hostname}:{host.port}</div>
                                                    </>
                                                ) : (
                                                    <div className="text-muted-foreground">{t('pf.tooltip.noHost')}</div>
                                                )}
                                                <div className="border-t border-border/40 pt-1 mt-1">
                                                    {rule.type === 'dynamic'
                                                        ? t('pf.tooltip.dynamicDesc')
                                                        : rule.type === 'local'
                                                            ? t('pf.tooltip.localDesc')
                                                            : t('pf.tooltip.remoteDesc')
                                                    }
                                                </div>
                                            </div>
                                        </TooltipContent>
                                    </Tooltip>
                                </TooltipProvider>
                            </div>
                            {(host || badges.length > 0) && (
                                <div className="mt-1 flex min-w-0 items-center gap-1.5 text-[11px] text-muted-foreground">
                                    {host && <span className="max-w-[45%] truncate" title={host.hostname}>{host.label || host.hostname}</span>}
                                    {badges.slice(0, 2).map((tag, i) => (
                                        <span key={i} title={tag} className="truncate rounded bg-secondary px-1.5 py-0.5">{tag}</span>
                                    ))}
                                    {badges.length > 2 && <span title={badges.slice(2).join(", ")}>+{badges.length-2}</span>}
                                </div>
                            )}
                        </div>
                        <div className="flex items-center gap-1 opacity-60 group-hover:opacity-100 focus-within:opacity-100 transition-opacity">
                            {isPending ? (
                                <Button
                                    size="icon"
                                    variant="ghost"
                                    className="h-7 w-7"
                                    disabled
                                >
                                    <Loader2 size={12} className="animate-spin" />
                                </Button>
                            ) : isStartable ? (
                                <Button
                                    size="icon"
                                    variant="ghost"
                                    className="h-7 w-7"
                                    aria-label={t("action.start")}
                                    onClick={(e) => {
                                        e.stopPropagation();
                                        onStart();
                                    }}
                                >
                                    <Play size={12} />
                                </Button>
                            ) : isStoppable ? (
                                <Button
                                    size="icon"
                                    variant="ghost"
                                    className="h-7 w-7"
                                    aria-label={t("action.stop")}
                                    onClick={(e) => {
                                        e.stopPropagation();
                                        onStop();
                                    }}
                                >
                                    <Square size={12} />
                                </Button>
                            ) : null}
                        </div>
                    </div>
                </div>
            </ContextMenuTrigger>
            <ContextMenuContent>
                <ContextMenuItem onClick={onEdit}>
                    <Pencil className="mr-2 h-4 w-4" /> {t('action.edit')}
                </ContextMenuItem>
                <ContextMenuItem onClick={onDuplicate}>
                    <Copy className="mr-2 h-4 w-4" /> {t('action.duplicate')}
                </ContextMenuItem>
                <ContextMenuSeparator />
                {isStartable && (
                    <ContextMenuItem onClick={onStart}>
                        <Play className="mr-2 h-4 w-4" /> {t('action.start')}
                    </ContextMenuItem>
                )}
                {isStoppable && (
                    <ContextMenuItem onClick={onStop}>
                        <Square className="mr-2 h-4 w-4" /> {t('action.stop')}
                    </ContextMenuItem>
                )}
                <ContextMenuSeparator />
                <ContextMenuItem className="text-destructive" onClick={onDelete}>
                    <Trash2 className="mr-2 h-4 w-4" /> {t('action.delete')}
                </ContextMenuItem>
            </ContextMenuContent>
        </ContextMenu>
    );
};

export default RuleCard;
