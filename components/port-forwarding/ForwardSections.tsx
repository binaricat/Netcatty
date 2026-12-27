import {
  ArrowDown,
  ArrowUp,
  ChevronDown,
  ChevronRight,
  Folder,
  FolderOpen,
  FolderPlus,
  MoreHorizontal,
  Pencil,
  Play,
  Square,
  Trash2,
  X,
} from "lucide-react";
import React, { useState } from "react";
import { useI18n } from "../../application/i18n/I18nProvider";
import type { ForwardLibrary } from "../../application/state/usePortForwardingLibrary";
import type { PortForwardingGroup as Group, PortForwardingRule as Rule } from "../../domain/models";
import { cn } from "../../lib/utils";
import { Button } from "../ui/button";
import { Dropdown, DropdownContent, DropdownTrigger } from "../ui/dropdown";
import { toast } from "../ui/toast";
import type { OrganizationAction } from "./ForwardOrganization";

type Controls = {
  library: ForwardLibrary;
  open: (action: OrganizationAction) => void;
  busy: boolean;
};

// Keep the same actions and counts when the inline editor leaves too little
// space for individual buttons. Extra transient statuses need a wider row.
function ToolbarChoices({ label, wide, children }: {
  label: string;
  wide?: boolean;
  children: React.ReactNode;
}) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <div className={wide ? "hidden @[880px]:contents" : "hidden @[640px]:contents"}>
        {children}
      </div>
      <Dropdown open={open} onOpenChange={setOpen}>
        <DropdownTrigger asChild>
          <Button
            size="sm"
            variant="secondary"
            className={cn("h-7 gap-1.5 px-2 text-xs", wide ? "@[880px]:hidden" : "@[640px]:hidden")}
          >
            {label}
            <ChevronDown size={12} />
          </Button>
        </DropdownTrigger>
        <DropdownContent align="start" keyboardNavigation>
          <div className="flex min-w-36 flex-col [&>button]:justify-start" onClick={() => setOpen(false)}>
            {children}
          </div>
        </DropdownContent>
      </Dropdown>
    </>
  );
}

export function ForwardToolbar({ library, open, busy }: Controls) {
  const { t } = useI18n();
  const { selected, filters, updateFilters, matches, rules } = library;
  const ids = selected.map((r) => r.id);
  const allSelected = !!selected.length && selected.length === matches.length;
  const statuses = ["active", "inactive", "connecting", "error", "unknown"] as const;
  const counts = new Map<string, number>();
  for (const rule of rules) counts.set(rule.status, (counts.get(rule.status) ?? 0) + 1);
  const visibleStatuses = (["all", ...statuses] as const).filter(
    status => (status !== "unknown" && status !== "connecting") || counts.has(status) || status === filters.status,
  );
  const currentCount = filters.status ? counts.get(filters.status) ?? 0 : rules.length;
  const activeFilters = [
    filters.groupId !== undefined &&
      (library.groupById.get(filters.groupId)?.name || t("pf.manage.ungrouped")),
    filters.hostId && (library.hostById.get(filters.hostId)?.label || filters.hostId),
    filters.type && t("pf.type." + filters.type),
    filters.autoStart !== undefined && t(filters.autoStart ? "pf.form.autoStart" : "pf.manage.manualStart"),
    ...(filters.tags ?? []),
  ].filter(Boolean);
  return (
    <div className="shrink-0 border-b border-border/40 px-4 py-2">
      <div className="flex flex-wrap items-center gap-1 text-xs">
        <input
          type="checkbox"
          className="mr-2 h-3.5 w-3.5 accent-primary"
          disabled={!matches.length || busy}
          title={t("pf.manage.selectAll")}
          aria-label={t("pf.manage.selectAll")}
          checked={allSelected}
          ref={(el) => {
            if (el) el.indeterminate = selected.length > 0 && !allSelected;
          }}
          onChange={() => library.setSelection(new Set(allSelected ? [] : matches.map((r) => r.id)))}
        />
        {selected.length ? (
          <>
            <span className="mr-2 min-w-0 truncate font-medium text-primary @max-[320px]:max-w-20">
              {t("pf.manage.selected", { count: ids.length })}
            </span>
            <ToolbarChoices label={t("common.more")}>
              {(["move", "addTags", "removeTags", "delete"] as const).map((kind) => (
                <Button
                  key={kind}
                  size="sm"
                  variant="ghost"
                  disabled={busy}
                  className={cn("h-7 px-2 text-xs", kind === "delete" && "text-destructive")}
                  onClick={() => open({ kind, ids })}
                >
                  {t(kind === "delete" ? "action.delete" : "pf.manage." + kind)}
                </Button>
              ))}
            </ToolbarChoices>
            <Button
              size="icon"
              variant="ghost"
              className="ml-auto h-7 w-7"
              aria-label={t("common.cancel")}
              onClick={() => library.setSelection(new Set())}
            >
              <X size={14} />
            </Button>
          </>
        ) : (
          <>
            <ToolbarChoices
              wide={visibleStatuses.length > 4}
              label={t("pf.manage." + (filters.status ?? "all")) + " " + currentCount}
            >
              {visibleStatuses.map((status) => {
                const key = status === "all" ? undefined : status;
                const count = key ? (counts.get(key) ?? 0) : rules.length;
                return (
                  <Button
                    key={status}
                    size="sm"
                    variant={filters.status === key ? "secondary" : "ghost"}
                    aria-pressed={filters.status === key}
                    className="h-7 gap-1.5 px-2.5 text-xs"
                    onClick={() => updateFilters({ ...filters, status: key })}
                  >
                    {key && (
                      <span
                        className={cn(
                          "h-1.5 w-1.5 rounded-full",
                          key === "active"
                            ? "bg-emerald-500"
                            : key === "error"
                              ? "bg-red-500"
                              : key === "connecting"
                                ? "bg-amber-500"
                                : "bg-muted-foreground/60",
                        )}
                      />
                    )}
                    {t("pf.manage." + status)}{" "}
                    <span className="tabular-nums text-muted-foreground">{count}</span>
                  </Button>
                );
              })}
            </ToolbarChoices>
            <Button
              variant="ghost"
              size="sm"
              className="ml-auto h-7 gap-1.5 text-xs @max-[360px]:w-7 @max-[360px]:px-0"
              aria-label={t("pf.manage.create")}
              title={t("pf.manage.create")}
              onClick={() => open({ kind: "create" })}
            >
              <FolderPlus size={14} />
              <span className="hidden @[360px]:inline">{t("pf.manage.create")}</span>
            </Button>
          </>
        )}
      </div>
      {library.filtered && (
        <div className="mt-2 flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
          <span>{t("pf.rulesCount", { count: matches.length })}</span>
          {activeFilters.map((label, i) => (
            <span key={i} className="max-w-40 truncate rounded bg-secondary px-2 py-1">
              {label}
            </span>
          ))}
          <button className="text-primary hover:underline" onClick={() => updateFilters({})}>
            {t("pf.manage.reset")}
          </button>
        </div>
      )}
    </div>
  );
}

export function ForwardGroupHeader({
  library,
  group,
  rules,
  open,
  busy,
  start,
  stop,
  canStart,
  canStop,
}: Controls & {
  group: Group | null;
  rules: Rule[];
  canStart: boolean;
  canStop: boolean;
  start: () => void;
  stop: () => void;
}) {
  const { t } = useI18n();
  const [menu, setMenu] = useState(false);
  const [over, setOver] = useState(false);
  const id = group?.id ?? "";
  const name = group?.name ?? t("pf.manage.ungrouped");
  const index = library.groups.findIndex((g) => g.id === id);
  const collapsed = library.collapsed.has(id);
  const active = rules.filter((r) => r.status === "active").length;
  const errors = rules.filter((r) => r.status === "error").length;
  const startLabel = t(library.filtered ? "pf.manage.startMatches" : "pf.manage.startGroup");
  const stopLabel = t(library.filtered ? "pf.manage.stopMatches" : "pf.manage.stopGroup");
  return (
    <div
      className={cn("rounded-md", over && "bg-primary/10 ring-1 ring-primary")}
      data-forward-group={id}
      onDragOver={(event) => {
        if (!event.dataTransfer.types.includes("rule-id")) return;
        event.preventDefault();
        event.dataTransfer.dropEffect = "move";
        setOver(true);
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node)) setOver(false);
      }}
      onDrop={(e) => {
        setOver(false);
        const ruleId = e.dataTransfer.getData("rule-id");
        if (!ruleId) return;
        e.preventDefault();
        library.moveRules([ruleId], id);
      }}
    >
      <div className="flex min-w-0 items-center gap-1 rounded-md px-1 py-1 hover:bg-secondary/40">
        <button
          className="flex min-w-0 flex-1 items-center gap-2 py-1 text-sm font-medium"
          aria-expanded={!collapsed}
          onClick={() => library.toggleCollapsed(id)}
        >
          <ChevronRight
            size={14}
            className={cn("shrink-0 transition-transform", !collapsed && "rotate-90")}
          />
          {collapsed ? (
            <Folder size={16} className="shrink-0 text-muted-foreground" />
          ) : (
            <FolderOpen size={16} className="shrink-0 text-muted-foreground" />
          )}
          <span className="truncate" title={name}>
            {name}
          </span>
          <span className="shrink-0 text-xs font-normal tabular-nums text-muted-foreground">
            {t("pf.manage.count", { active, count: rules.length })}
          </span>
          {errors > 0 && (
            <span className="text-xs text-destructive">
              {t("pf.manage.error")} {errors}
            </span>
          )}
        </button>
        <Button
          variant="ghost"
          size="icon"
          className="h-7 w-7"
          disabled={busy || !canStart}
          title={startLabel}
          aria-label={startLabel + " " + name}
          onClick={start}
        >
          <Play size={13} />
        </Button>
        <Button
          variant="ghost"
          size="icon"
          className="h-7 w-7"
          disabled={busy || !canStop}
          title={stopLabel}
          aria-label={stopLabel + " " + name}
          onClick={stop}
        >
          <Square size={13} />
        </Button>
        {group ? (
          <Dropdown open={menu} onOpenChange={setMenu}>
            <DropdownTrigger asChild>
              <Button
                size="icon"
                variant="ghost"
                className="h-7 w-7"
                aria-label={t("pf.manage.more") + " " + name}
              >
                <MoreHorizontal size={16} />
              </Button>
            </DropdownTrigger>
            <DropdownContent align="end" className="w-44">
              {(["rename", "up", "down", "remove"] as const).map((kind) => {
                const Icon = { rename: Pencil, up: ArrowUp, down: ArrowDown, remove: Trash2 }[kind];
                return (
                  <Button
                    key={kind}
                    variant="ghost"
                    className={cn(
                      "h-8 w-full justify-start gap-2 text-xs",
                      kind === "remove" && "text-destructive",
                    )}
                    disabled={
                      busy ||
                      (kind === "up" && index === 0) ||
                      (kind === "down" && index === library.groups.length - 1)
                    }
                    onClick={async () => {
                      setMenu(false);
                      if (kind === "up" || kind === "down") {
                        try {
                          await library.shiftGroup(id, kind === "up" ? -1 : 1);
                        } catch {
                          toast.error(t("pf.manage.saveFailed"));
                        }
                      } else open({ kind, group });
                    }}
                  >
                    <Icon size={13} />
                    {t("pf.manage." + kind)}
                  </Button>
                );
              })}
            </DropdownContent>
          </Dropdown>
        ) : (
          <div className="w-7" />
        )}
      </div>
      {!collapsed && !rules.length && (
        <div className="rounded-lg border border-dashed border-border/60 p-3 text-center text-xs text-muted-foreground">
          {t("pf.manage.emptyGroup")}
        </div>
      )}
    </div>
  );
}
