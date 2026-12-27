import { Check, ChevronDown, ListFilter, ArrowDownWideNarrow } from "lucide-react";
import React, { useRef, useState } from "react";
import { useI18n } from "../../application/i18n/I18nProvider";
import type { ForwardLibrary } from "../../application/state/usePortForwardingLibrary";
import type { ForwardMetadata } from "../../application/state/usePortForwardingState";
import { forwardSortModes, normalizeForwardTags } from "../../domain/portForwardingLibrary";
import type { PortForwardingGroup as Group, PortForwardingRule as Rule } from "../../domain/models";
import { Button } from "../ui/button";
import { Dialog, DialogContent, DialogTitle, DialogFooter } from "../ui/dialog";
import { Dropdown, DropdownContent, DropdownTrigger } from "../ui/dropdown";
import { Input } from "../ui/input";
import { TagFilterDropdown } from "../ui/tag-filter-dropdown";
import { toast } from "../ui/toast";
import { VaultDeleteConfirmDialog } from "../vault/VaultDeleteConfirmDialog";

const selectClass =
  "h-9 min-w-0 max-w-full rounded-md bg-background border border-border/70 px-2 text-sm text-foreground";

function GroupPicker({
  groups,
  value,
  onChange,
}: {
  groups: Group[];
  value?: string;
  onChange: (id: string) => void;
}) {
  const { t } = useI18n();
  return (
    <label className="flex flex-col gap-1 text-xs text-muted-foreground">
      {t("hostForm.field.group")}
      <select className={selectClass} value={value ?? ""} onChange={(e) => onChange(e.target.value)}>
        <option value="">{t("pf.manage.ungrouped")}</option>
        {groups.map((g) => (
          <option key={g.id} value={g.id}>
            {g.name}
          </option>
        ))}
      </select>
    </label>
  );
}

function TagsField({
  tags,
  options,
  onChange,
}: {
  tags: string[];
  options: string[];
  onChange: (tags: string[]) => void;
}) {
  const { t } = useI18n();
  const inputRef = useRef<HTMLInputElement>(null);
  // Preserve separators while typing, but drop the raw text when the parent
  // replaces the draft (including reopening the very same rule).
  const [typed, setTyped] = useState<{ text: string; tags: string[] } | null>(null);
  const input = typed && typed.tags === tags ? typed.text : tags.join(", ");
  const [focus, setFocus] = useState(false);
  const parts = input.split(/[,\u060C\uFF0C]/);
  const last = parts.pop()?.trim() ?? "";
  const matches = options
    .filter((tag) => !tags.includes(tag) && tag.toLowerCase().includes(last.toLowerCase()))
    .slice(0, 8);
  const change = (value: string) => {
    const next = normalizeForwardTags(value.split(/[,\u060C\uFF0C]/));
    setTyped({ text: value, tags: next });
    onChange(next);
  };
  return (
    <div
      className="relative space-y-1.5"
      onFocus={() => setFocus(true)}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setFocus(false);
      }}
    >
      <label className="flex flex-col gap-1 text-xs text-muted-foreground">
        {t("hostForm.field.tags")}
        <Input
          ref={inputRef}
          value={input}
          className="h-9 text-sm text-foreground"
          placeholder={t("pf.manage.tagsHint")}
          onChange={(e) => change(e.target.value)}
          onKeyDown={(e) => {
            if (!e.nativeEvent.isComposing && e.key === "Enter") {
              e.preventDefault();
              change(tags.join(", ") + (tags.length ? ", " : ""));
            }
          }}
        />
      </label>
      {focus && matches.length > 0 && (
        <div className="absolute bottom-full z-10 mb-1 flex max-h-32 w-full flex-wrap gap-1 overflow-y-auto rounded-md border bg-popover p-2 shadow-md">
          {matches.map((tag) => (
            <button
              key={tag}
              type="button"
              className="max-w-full truncate rounded bg-secondary/60 px-2 py-1 text-xs hover:bg-secondary"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => {
                inputRef.current?.focus();
                change([...normalizeForwardTags(parts), tag].join(", ") + ", ");
              }}
            >
              {tag}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

export function OrganizationFields({
  library,
  draft,
  onChange,
}: {
  library: Pick<ForwardLibrary, "groups" | "tags">;
  draft: ForwardMetadata;
  onChange: (patch: ForwardMetadata) => void;
}) {
  return (
    <>
      <GroupPicker
        groups={library.groups}
        value={draft.groupId}
        onChange={(id) => onChange({ groupId: id || undefined })}
      />
      <TagsField tags={draft.tags ?? []} options={library.tags} onChange={(tags) => onChange({ tags })} />
    </>
  );
}

export type OrganizationAction =
  | { kind: "create" }
  | { kind: "rename"; group: Group }
  | { kind: "remove"; group: Group }
  | { kind: "addTags" | "removeTags" | "move"; ids: string[] }
  | { kind: "delete"; ids: string[] };

export function OrganizationDialog({
  library,
  action,
  close,
  onDelete,
}: {
  library: ForwardLibrary;
  action: OrganizationAction;
  close: () => void;
  onDelete: (ids: string[]) => Promise<void>;
}) {
  const { t } = useI18n();
  const [value, setValue] = useState(action.kind === "rename" ? action.group.name : "");
  const [tags, setTags] = useState<string[]>([]);
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);
  if (action.kind === "remove" || action.kind === "delete") {
    const remove = action.kind === "remove";
    return (
      <VaultDeleteConfirmDialog
        open
        disabled={pending}
        onOpenChange={(open) => {
          if (!open && !pending) close();
        }}
        title={t(remove ? "pf.manage.remove" : "action.delete")}
        description={
          remove
            ? t("pf.manage.removeDesc", { name: action.group.name })
            : t("pf.manage.deleteDesc", { count: action.ids.length })
        }
        onConfirm={async () => {
          setPending(true);
          try {
            if (remove) await library.removeGroup(action.group.id);
            else await onDelete(action.ids);
            close();
          } catch {
            toast.error(t("pf.manage.saveFailed"));
          } finally {
            setPending(false);
          }
        }}
      />
    );
  }
  const isName = action.kind === "create" || action.kind === "rename";
  async function save() {
    if (pending) return;
    setPending(true);
    try {
      if (action.kind === "create" || action.kind === "rename") {
        const saved = await library.saveGroup(value, action.kind === "rename" ? action.group : undefined);
        if (!saved) {
          setError(t("pf.manage.duplicate"));
          return;
        }
      } else if (action.kind === "move") library.moveRules(action.ids, value);
      else if (action.kind === "addTags" || action.kind === "removeTags") {
        library.editTags(action.ids, tags, action.kind === "removeTags");
      }
      close();
    } catch {
      setError(t("pf.manage.saveFailed"));
    } finally {
      setPending(false);
    }
  }
  return (
    <Dialog open onOpenChange={(open) => !open && !pending && close()}>
      <DialogContent className="max-w-sm" aria-describedby={undefined}>
        <DialogTitle>{t("pf.manage." + action.kind)}</DialogTitle>
        {isName ? (
          <Input
            autoFocus
            disabled={pending}
            value={value}
            aria-label={t("hostForm.field.group")}
            onChange={(e) => {
              setValue(e.target.value);
              setError("");
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.nativeEvent.isComposing && value.trim()) void save();
            }}
          />
        ) : action.kind === "move" ? (
          <GroupPicker groups={library.groups} value={value} onChange={setValue} />
        ) : (
          <TagsField options={library.tags} tags={tags} onChange={setTags} />
        )}
        {error && (
          <div role="alert" className="text-sm text-destructive">
            {error}
          </div>
        )}
        <DialogFooter>
          <Button variant="ghost" disabled={pending} onClick={close}>
            {t("common.cancel")}
          </Button>
          <Button disabled={pending || (isName ? !value.trim() : action.kind !== "move" && !tags.length)} onClick={save}>
            {t("common.save")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function ForwardMenus({ library }: { library: ForwardLibrary }) {
  const { t } = useI18n();
  const { filters, updateFilters, tags, relays, groups, sortMode } = library;
  const [sorting, setSorting] = useState(false);
  const sortLabel = t("sort." + sortMode);
  return (
    <>
      <TagFilterDropdown
        allTags={tags}
        selectedTags={filters.tags ?? []}
        className="h-10 w-7 @[480px]:w-10"
        onChange={(values) => updateFilters({ ...filters, tags: values })}
      />
      <Dropdown>
        <DropdownTrigger asChild>
          <Button
            variant="ghost"
            size="icon"
            className="h-10 w-7 @[480px]:w-10"
            title={t("pf.manage.filters")}
            aria-label={t("pf.manage.filters")}
          >
            <ListFilter size={16} />
            <ChevronDown size={10} />
          </Button>
        </DropdownTrigger>
        <DropdownContent align="end" className="flex w-60 flex-col gap-2 p-3 text-xs text-muted-foreground">
          {t("hostForm.field.group")}
          <select
            className={selectClass}
            aria-label={t("hostForm.field.group")}
            value={filters.groupId ?? "*"}
            onChange={(e) =>
              updateFilters({ ...filters, groupId: e.target.value === "*" ? undefined : e.target.value })
            }
          >
            <option value="*">{t("pf.manage.all")}</option>
            <option value="">{t("pf.manage.ungrouped")}</option>
            {groups.map((g) => (
              <option key={g.id} value={g.id}>
                {g.name}
              </option>
            ))}
          </select>
          {t("pf.tooltip.relayHost")}
          <select
            className={selectClass}
            aria-label={t("pf.tooltip.relayHost")}
            value={filters.hostId ?? ""}
            onChange={(e) => updateFilters({ ...filters, hostId: e.target.value || undefined })}
          >
            <option value="">{t("pf.manage.all")}</option>
            {relays.map((h) => (
              <option key={h.id} value={h.id}>
                {h.label || h.hostname}
              </option>
            ))}
          </select>
          {t("pf.manage.type")}
          <select
            className={selectClass}
            aria-label={t("pf.manage.type")}
            value={filters.type ?? ""}
            onChange={(e) =>
              updateFilters({ ...filters, type: (e.target.value || undefined) as Rule["type"] })
            }
          >
            <option value="">{t("pf.manage.all")}</option>
            {["local", "remote", "dynamic"].map((type) => (
              <option key={type} value={type}>
                {t("pf.type." + type)}
              </option>
            ))}
          </select>
          {t("pf.form.autoStart")}
          <select
            className={selectClass}
            aria-label={t("pf.form.autoStart")}
            value={String(filters.autoStart ?? "")}
            onChange={(e) =>
              updateFilters({ ...filters, autoStart: e.target.value ? e.target.value === "true" : undefined })
            }
          >
            <option value="">{t("pf.manage.all")}</option>
            <option value="true">{t("pf.form.autoStart")}</option>
            <option value="false">{t("pf.manage.manualStart")}</option>
          </select>
          <Button size="sm" variant="ghost" onClick={() => updateFilters({})}>
            {t("pf.manage.reset")}
          </Button>
        </DropdownContent>
      </Dropdown>
      <Dropdown open={sorting} onOpenChange={setSorting}>
        <DropdownTrigger asChild>
          <Button variant="ghost" title={sortLabel} aria-label={sortLabel} className="h-10 w-7 gap-1 px-0 @[480px]:w-10 @[960px]:w-auto @[960px]:px-2">
            <ArrowDownWideNarrow size={16} />
            <span className="hidden max-w-32 truncate text-xs @[960px]:inline">{sortLabel}</span>
            <ChevronDown size={10} />
          </Button>
        </DropdownTrigger>
        <DropdownContent align="end" className="max-h-[70vh] w-48 overflow-y-auto">
          {forwardSortModes.map((mode) => (
            <Button
              key={mode}
              variant={sortMode === mode ? "secondary" : "ghost"}
              className="h-8 w-full justify-start"
              onClick={() => {
                library.setSortMode(mode);
                setSorting(false);
              }}
            >
              {t("sort." + mode)}
              {sortMode === mode && <Check size={14} className="ml-auto" />}
            </Button>
          ))}
        </DropdownContent>
      </Dropdown>
    </>
  );
}
