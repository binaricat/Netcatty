import assert from "node:assert/strict";
import test from "node:test";
import type { PortForwardingRule as Rule } from "./models";
import {
  changedForwardFields,
  filterForwardRules,
  groupForwardRules,
  isForwardSort,
  normalizeForwardGroups,
  normalizeForwardTags,
  sortForwardRules,
} from "./portForwardingLibrary";
import { readStoredStringValue } from "../application/state/useStoredString";
import { STORAGE_KEY_PF_SORT_MODE } from "../infrastructure/config/storageKeys";

const hosts = new Map([["h", { label: "Relay", hostname: "relay.example.com" }]]);
const rule: Rule = {
  id: "b",
  label: "Web",
  type: "local",
  localPort: 10000,
  bindAddress: "localhost",
  remotePort: 80,
  hostId: "h",
  order: 1,
  status: "inactive",
  createdAt: 1,
};
const rules: Rule[] = [
  { ...rule, id: "a", localPort: 900, order: 2, groupId: "g", tags: ["prod"], autoStart: true },
  rule,
  { ...rule, id: "c", type: "dynamic", remotePort: undefined, order: 3 },
  { ...rule, id: "d", type: "remote", localPort: 5000, remotePort: 100, order: 4 },
];
const ids = (items: Rule[]) => items.map((r) => r.id).join("");

test("forward sort is validated on reload and ignores obsolete modes", (t) => {
  const old = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  t.after(() =>
    old
      ? Object.defineProperty(globalThis, "localStorage", old)
      : Reflect.deleteProperty(globalThis, "localStorage"),
  );
  let value = "az";
  Object.defineProperty(globalThis, "localStorage", { configurable: true, value: { getItem: () => value } });
  const read = () => readStoredStringValue(STORAGE_KEY_PF_SORT_MODE, "manual", isForwardSort);
  assert.equal(read(), "az");
  value = "ip";
  assert.equal(read(), "manual");
});
test("stable sorting uses numeric endpoint ports, puts missing ports last and preserves manual order", () => {
  assert.equal(ids(sortForwardRules(rules, "localAsc", hosts)), "dabc");
  assert.equal(ids(sortForwardRules(rules, "remoteDesc", hosts)), "dbac");
  assert.equal(ids(sortForwardRules(rules, "az", hosts)), "bacd");
  assert.equal(ids(sortForwardRules([...rules].reverse(), "newest", hosts)), "bacd");
  assert.equal(ids(sortForwardRules(rules, "manual", hosts)), "bacd");
  assert.equal(ids(rules), "abcd");
});
test("tag, host, search and auto-start filters compose; unresolved groups remain visible", () => {
  const groups = normalizeForwardGroups([
    { id: "g", name: " Production " },
    { id: "empty", name: "Empty" },
    null,
  ]);
  const byId = new Map(groups.map((g) => [g.id, g]));
  assert.equal(
    ids(
      filterForwardRules(rules, { search: " EXAMPLE ", tags: ["prod", "dev"], autoStart: true }, hosts, byId),
    ),
    "a",
  );
  assert.equal(ids(filterForwardRules(rules, { search: "production" }, hosts, byId)), "a");
  assert.equal(ids(filterForwardRules(rules, { type: "dynamic", status: "inactive" }, hosts, byId)), "c");
  assert.equal(ids(filterForwardRules(rules, { groupId: "" }, hosts, new Map())), "abcd");
  assert.deepEqual(
    groupForwardRules(rules, groups, false).map((b) => ids(b.rules)),
    ["a", "", "bcd"],
  );
  assert.deepEqual(
    groupForwardRules(rules, groups, true).map((b) => ids(b.rules)),
    ["a", "bcd"],
  );
  assert.deepEqual(normalizeForwardTags([" a", "a", "", null]), ["a"]);
});

test("metadata edits cannot revert runtime or ordering changes, and recent usage survives reload", () => {
  const original = rules[0];
  assert.deepEqual(
    changedForwardFields(original, {
      ...original,
      groupId: undefined,
      order: 999,
      status: "active",
      lastUsedAt: 33,
    }),
    { groupId: undefined },
  );
  assert.equal(ids(sortForwardRules(rules, "lastUsed", hosts, { d: 150, c: 200 })), "cdba");
});
