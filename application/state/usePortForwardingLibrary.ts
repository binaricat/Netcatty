import { useMemo, useState } from "react";
import type { Host, PortForwardingGroup as Group } from "../../domain/models";
import {
  filterForwardRules,
  groupForwardRules,
  hasForwardFilters,
  isForwardSort,
  normalizeForwardTags,
  sortForwardRules,
  type ForwardFilters,
  type ForwardSort,
} from "../../domain/portForwardingLibrary";
import { getNextVaultOrder, reorderVaultItems } from "../../domain/vaultOrder";
import {
  STORAGE_KEY_PF_COLLAPSED,
  STORAGE_KEY_PF_GROUPED,
  STORAGE_KEY_PF_SORT_MODE,
  STORAGE_KEY_PF_LAST_USED,
} from "../../infrastructure/config/storageKeys";
import { mutateForwardGroups, useForwardGroups } from "./portForwardingGroupsStorage";
import type { UsePortForwardingStateResult } from "./usePortForwardingState";
import { useStoredBoolean } from "./useStoredBoolean";
import { useStoredString } from "./useStoredString";

function readCollapsed(value: string) {
  try {
    const ids = JSON.parse(value);
    if (Array.isArray(ids)) return new Set<string>(ids);
  } catch {
    /* Ignore corrupted view preferences. */
  }
  return new Set<string>();
}

export function usePortForwardingLibrary(
  { rules, updateMetadata, reorderRule }: Pick<UsePortForwardingStateResult, "rules" | "updateMetadata" | "reorderRule">,
  hosts: Host[],
) {
  const groups = useForwardGroups();
  const [grouped, setGrouped] = useStoredBoolean(STORAGE_KEY_PF_GROUPED, true);
  const [collapsedRaw, setCollapsed] = useStoredString<string>(STORAGE_KEY_PF_COLLAPSED, "[]");
  const [lastUsed] = useStoredString<string>(STORAGE_KEY_PF_LAST_USED, "{}");
  const recent = useMemo(() => {
    try {
      return JSON.parse(lastUsed) ?? {};
    } catch {
      return {};
    }
  }, [lastUsed]);
  const [filteredCollapsed, setFilteredCollapsed] = useState(new Set<string>());
  const [sortMode, setSortMode] = useStoredString<ForwardSort>(
    STORAGE_KEY_PF_SORT_MODE,
    "manual",
    isForwardSort,
  );
  const [filters, setFilters] = useState<ForwardFilters>({});
  const [selection, setSelection] = useState(new Set<string>());
  const hostById = useMemo(() => new Map(hosts.map((h) => [h.id, h])), [hosts]);
  const groupById = useMemo(() => new Map(groups.map((g) => [g.id, g])), [groups]);
  const relays = useMemo(() => {
    const used = new Set(rules.map((r) => r.hostId));
    return hosts.filter((h) => used.has(h.id)).sort((a, b) => (a.label || a.hostname).localeCompare(b.label || b.hostname));
  }, [rules, hosts]);
  const tags = useMemo(() => normalizeForwardTags(rules.flatMap((r) => r.tags ?? [])).sort(), [rules]);
  const filtered = hasForwardFilters(filters);
  // Search opens matching sections without overwriting the user's normal layout.
  const collapsed = useMemo(
    () => (filtered ? filteredCollapsed : readCollapsed(collapsedRaw)),
    [collapsedRaw, filtered, filteredCollapsed],
  );
  const matches = useMemo(
    () =>
      sortForwardRules(filterForwardRules(rules, filters, hostById, groupById), sortMode, hostById, recent),
    [filters, groupById, hostById, rules, sortMode, recent],
  );
  const showGroups = grouped && groups.length > 0;
  const sections = useMemo(
    () => (showGroups ? groupForwardRules(matches, groups, filtered) : [{ group: null, rules: matches }]),
    [matches, groups, filtered, showGroups],
  );
  const selected = matches.filter((r) => selection.has(r.id));
  const targets = selected.length ? selected : matches;
  const selectionIds = selected.map((rule) => rule.id);

  function updateFilters(next: ForwardFilters) {
    setFilteredCollapsed(new Set());
    setFilters(next);
    setSelection(new Set());
  }
  function toggleSelection(id: string) {
    const next = new Set(selectionIds);
    if (!next.delete(id)) next.add(id);
    setSelection(next);
  }
  function toggleCollapsed(id: string) {
    const next = new Set(collapsed);
    if (!next.delete(id)) next.add(id);
    if (filtered) return setFilteredCollapsed(next);
    setCollapsed(JSON.stringify([...next].filter((key) => !key || groupById.has(key))));
  }
  async function saveGroup(name: string, existing?: Group) {
    const value = name.trim();
    const saved = await mutateForwardGroups((current) => {
      if (!value || current.some((g) => g.id !== existing?.id && g.name.toLowerCase() === value.toLowerCase()))
        return null;
      if (existing) {
        if (!current.some((g) => g.id === existing.id)) throw new Error("pf.manage.saveFailed");
        return current.map((g) => (g.id === existing.id ? { ...g, name: value } : g));
      }
      return [
        ...current,
        { id: crypto.randomUUID(), name: value, order: getNextVaultOrder(current), createdAt: Date.now() },
      ];
    });
    if (saved && !existing) {
      setGrouped(true);
      updateFilters({});
    }
    return saved;
  }
  async function removeGroup(id: string) {
    await mutateForwardGroups((current) => current.filter((g) => g.id !== id));
    updateMetadata(
      rules.filter((r) => r.groupId === id).map((r) => r.id),
      (rule) => rule.groupId === id ? { groupId: undefined } : {},
    );
    if (filters.groupId === id) updateFilters({ ...filters, groupId: undefined });
  }
  async function shiftGroup(id: string, offset: -1 | 1) {
    await mutateForwardGroups((current) => {
      const index = current.findIndex((g) => g.id === id);
      const target = current[index + offset];
      if (index < 0 || !target) return null;
      return reorderVaultItems(current, id, target.id, offset < 0 ? "before" : "after");
    });
  }
  const reorderWithinSection: UsePortForwardingStateResult["reorderRule"] = (source, target, position) => {
    if (showGroups) {
      // Missing group definitions share the Ungrouped section with unassigned rules.
      const groupFor = (id: string) => {
        const groupId = rules.find((rule) => rule.id === id)?.groupId;
        return groupId ? groupById.get(groupId)?.id : undefined;
      };
      if (groupFor(source) !== groupFor(target)) return;
    }
    reorderRule(source, target, position);
  };
  function moveRules(ids: string[], groupId: string) {
    if (groupId && !groupById.has(groupId)) return;
    updateMetadata(ids, () => ({ groupId: groupId || undefined }));
    if (collapsed.has(groupId)) toggleCollapsed(groupId);
    setSelection(new Set());
  }
  function editTags(ids: string[], values: string[], remove: boolean) {
    updateMetadata(ids, (r) => ({
      tags: remove
        ? (r.tags ?? []).filter((tag) => !values.includes(tag))
        : normalizeForwardTags([...(r.tags ?? []), ...values]),
    }));
    setSelection(new Set());
  }

  return {
    rules,
    matches,
    sections,
    selected,
    selection,
    filters,
    filtered,
    targets,
    groups,
    tags,
    relays,
    hostById,
    groupById,
    grouped,
    showGroups,
    setGrouped,
    collapsed,
    toggleCollapsed,
    sortMode,
    setSortMode,
    updateFilters,
    toggleSelection,
    setSelection,
    saveGroup,
    removeGroup,
    shiftGroup,
    reorderWithinSection,
    moveRules,
    editTags,
  };
}
export type ForwardLibrary = ReturnType<typeof usePortForwardingLibrary>;
