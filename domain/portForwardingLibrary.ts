import type { Host, PortForwardingGroup, PortForwardingRule as Rule } from "./models";
import { sortByVaultOrder } from "./vaultOrder";

export const forwardSortModes = [
  "manual",
  "az",
  "za",
  "newest",
  "oldest",
  "localAsc",
  "localDesc",
  "remoteAsc",
  "remoteDesc",
  "relay",
  "lastUsed",
  "status",
] as const;
export type ForwardSort = (typeof forwardSortModes)[number];
export const isForwardSort = (value: string | null): value is ForwardSort =>
  forwardSortModes.some((mode) => mode === value);

type Relays = ReadonlyMap<string, Pick<Host, "label" | "hostname">>;
const relayName = (hosts: Relays, rule: Rule) => {
  const host = hosts.get(rule.hostId);
  return host?.label || host?.hostname || "";
};
const statusRank = { active: 0, connecting: 1, error: 2, inactive: 3, unknown: 4 };

// Remote forwarding listens on the relay (stored as localPort).
function endpointPort(rule: Rule, local: boolean) {
  if (rule.type === "dynamic") return local ? rule.localPort : undefined;
  return (rule.type === "local") === local ? rule.localPort : rule.remotePort;
}

export function sortForwardRules(
  rules: readonly Rule[],
  mode: ForwardSort,
  hosts: Relays,
  recent: Record<string, number> = {},
) {
  const ordered = sortByVaultOrder(rules);
  if (mode === "manual") return ordered;
  // Array.sort is stable. Equal values retain the manual order, including its ID fallback.
  return ordered.sort((a, b) => {
    switch (mode) {
      case "az":
        return a.label.localeCompare(b.label);
      case "za":
        return b.label.localeCompare(a.label);
      case "newest":
        return b.createdAt - a.createdAt;
      case "oldest":
        return a.createdAt - b.createdAt;
      case "relay":
        return relayName(hosts, a).localeCompare(relayName(hosts, b));
      case "status":
        return statusRank[a.status] - statusRank[b.status];
      case "lastUsed":
        return (
          Math.max(recent[b.id] || 0, b.lastUsedAt || 0) - Math.max(recent[a.id] || 0, a.lastUsedAt || 0)
        );
      default: {
        const local = mode.startsWith("local");
        const x = endpointPort(a, local);
        const y = endpointPort(b, local);
        if (x == null || y == null) return Number(x == null) - Number(y == null);
        return mode.endsWith("Asc") ? x - y : y - x;
      }
    }
  });
}

export function normalizeForwardGroups(value: unknown): PortForwardingGroup[] {
  const seen = new Set<string>();
  if (!Array.isArray(value)) return [];
  return sortByVaultOrder<PortForwardingGroup>(
    value.flatMap((group, index) => {
      if (
        !group ||
        typeof group.id !== "string" ||
        !group.id ||
        seen.has(group.id) ||
        typeof group.name !== "string" ||
        !group.name.trim()
      )
        return [];
      seen.add(group.id);
      return [
        {
          id: group.id,
          name: group.name.trim(),
          createdAt: Number.isFinite(group.createdAt) ? group.createdAt : 0,
          order: Number.isFinite(group.order) ? group.order : (index + 1) * 1000,
        },
      ];
    }),
  );
}

export function normalizeForwardTags(tags: unknown): string[] {
  if (!Array.isArray(tags)) return [];
  return [
    ...new Set(
      tags
        .filter((t): t is string => typeof t === "string")
        .map((t) => t.trim())
        .filter(Boolean),
    ),
  ];
}

export interface ForwardFilters {
  search?: string;
  tags?: string[];
  groupId?: string;
  hostId?: string;
  type?: Rule["type"];
  status?: Rule["status"];
  autoStart?: boolean;
}

export const hasForwardFilters = (f: ForwardFilters) =>
  !!(
    f.search?.trim() ||
    f.tags?.length ||
    f.groupId !== undefined ||
    f.hostId ||
    f.type ||
    f.status ||
    f.autoStart !== undefined
  );

export function filterForwardRules(
  rules: readonly Rule[],
  f: ForwardFilters,
  hosts: Relays,
  groups: ReadonlyMap<string, PortForwardingGroup>,
) {
  const term = f.search?.trim().toLowerCase();
  return rules.filter((r) => {
    const group = groups.get(r.groupId);
    if (f.groupId !== undefined && (group?.id ?? "") !== f.groupId) return false;
    if (f.type && f.type !== r.type) return false;
    if (f.status && f.status !== r.status) return false;
    if (f.hostId && f.hostId !== r.hostId) return false;
    if (f.autoStart !== undefined && !!r.autoStart !== f.autoStart) return false;
    if (f.tags?.length && !f.tags.some((tag) => r.tags?.includes(tag))) return false;
    if (!term) return true;
    const host = hosts.get(r.hostId);
    return [
      r.label,
      r.type,
      r.localPort,
      r.bindAddress,
      r.remoteHost,
      r.remotePort,
      host?.hostname,
      host?.label,
      group?.name,
      ...(r.tags ?? []),
    ].some((v) => v != null && String(v).toLowerCase().includes(term));
  });
}

export function groupForwardRules(rules: Rule[], groups: PortForwardingGroup[], hideEmpty: boolean) {
  const buckets = new Map(groups.map((group) => [group.id, [] as Rule[]]));
  const ungrouped: Rule[] = [];
  for (const rule of rules) (buckets.get(rule.groupId) ?? ungrouped).push(rule);
  return [
    ...groups.map((group) => ({ group, rules: buckets.get(group.id)! })),
    { group: null, rules: ungrouped },
  ].filter((bucket) => !hideEmpty || bucket.rules.length);
}

// A draft may outlive reordering, group changes and runtime events. Apply only
// configuration fields actually edited, including explicit clears.
export function changedForwardFields(original: Rule, draft: Partial<Rule>): Partial<Rule> {
  const editable = [
    "label",
    "type",
    "localPort",
    "remoteHost",
    "remotePort",
    "bindAddress",
    "hostId",
    "autoStart",
    "autoReconnect",
    "groupId",
    "tags",
  ] as const;
  return Object.fromEntries(
    editable.filter((key) => key in draft && original[key] !== draft[key]).map((key) => [key, draft[key]]),
  );
}
