import assert from "node:assert/strict";
import test from "node:test";
import { useEffect, useState } from "react";
import type { JsonValue } from "@netcatty/plugin-contract";
import { registerHostReactView, usePluginViewport, useViewVisible, useVisibleInterval } from "./hostReconciler.js";

function host(Panel: () => null) {
  let receive: (message: JsonValue) => void;
  const unexpected = () => assert.fail("Visibility should only use view messaging");
  const registration = registerHostReactView({
    onDidReceiveMessage(_id, cb) { receive = cb; return { dispose() { receive = () => {}; } }; },
    postMessage() {},
    getState: unexpected,
    setState: unexpected,
    setBadge: unexpected,
    open: unexpected,
  }, "page", Panel);
  return {
    open: (instanceId = "one") => receive({ kind: "host-ui.open", instanceId }),
    resize: (width: number) => receive({ kind: "host-ui.viewport", instanceId: "one", width, height: 300 }),
    visible: (visible: JsonValue, instanceId = "one") => receive({ kind: "host-ui.visibility", instanceId, visible }),
    close: (instanceId = "one") => receive({ kind: "host-ui.close", instanceId }),
    dispose: registration.dispose,
  };
}

test("visibility is per mounted instance, leaves timers for drafts and alarms alone, and does not remount", t => {
  t.mock.timers.enable({ apis: ["setInterval", "setTimeout"] });
  const pages: Array<{ refresh: number; alarms: number; saved: boolean; width?: number; visible?: boolean }> = [];
  let cleanups = 0;
  const h = host(function Panel() {
    const [page] = useState(() => {
      pages.push({ refresh: 0, alarms: 0, saved: false });
      return pages.at(-1)!;
    });
    page.visible = useViewVisible();
    page.width = usePluginViewport()?.width;
    useVisibleInterval(() => { page.refresh++; }, 100);
    useEffect(() => {
      const save = setTimeout(() => { page.saved = true; }, 150);
      const alarm = setInterval(() => { page.alarms++; }, 100);
      return () => { cleanups++; clearInterval(alarm); clearTimeout(save); };
    }, [page]);
    return null;
  });
  t.after(h.dispose);
  h.open();
  h.open("two");
  const [one, two] = pages;
  h.visible("false");
  h.visible(false, "alien");
  assert.equal(one.visible, true);
  h.visible(false);
  h.resize(400);
  h.visible(false);
  t.mock.timers.tick(1000);
  assert.deepEqual(one, { visible: false, width: 400, refresh: 1, saved: true, alarms: 10 });
  assert.deepEqual(two, { visible: true, width: undefined, refresh: 11, saved: true, alarms: 10 });
  h.visible(true);
  h.visible(true);
  assert.equal(one.refresh, 2);
  assert.equal(one.width, 400);
  for (let i = 0; i < 100; ++i) {
    h.visible(false);
    h.visible(true);
  }
  t.mock.timers.tick(100);
  assert.equal(one.refresh, 103);
  assert.equal(two.refresh, 12);
  assert.equal(pages.length, 2);
  assert.equal(cleanups, 0);
  h.visible(false);
  h.close();
  h.visible(true);
  h.dispose();
  t.mock.timers.tick(1000);
  assert.equal(one.refresh, 103);
  assert.equal(two.refresh, 12);
  assert.equal(cleanups, 2);
});

test("slow refresh never overlaps, resumes once after settlement and cannot restart a closed view", async t => {
  t.mock.timers.enable({ apis: ["setInterval"] });
  let finish!: () => void;
  let starts = 0;
  const h = host(function Panel() {
    useVisibleInterval(() => new Promise<void>(resolve => { starts++; finish = resolve; }), 100);
    return null;
  });
  t.after(h.dispose);
  h.open();
  t.mock.timers.tick(1000);
  h.visible(false);
  h.visible(true);
  h.visible(false);
  h.visible(true);
  assert.equal(starts, 1);
  finish();
  await Promise.resolve();
  assert.equal(starts, 2);
  h.visible(false);
  h.visible(true);
  const stale = finish;
  h.close();
  h.open();
  stale();
  await Promise.resolve();
  assert.equal(starts, 3);
  h.close();
  t.mock.timers.tick(1000);
  finish();
  await Promise.resolve();
  assert.equal(starts, 3);
});

test("null and invalid intervals stay disabled, latest callback runs without resetting the timer", t => {
  t.mock.timers.enable({ apis: ["setInterval"] });
  const calls: number[] = [];
  const h = host(function Panel() {
    const width = usePluginViewport()?.width;
    const delay = width === undefined ? null : width < 10 ? 0 : 100;
    useVisibleInterval(() => { calls.push(width!); }, delay);
    return null;
  });
  t.after(h.dispose);
  h.open();
  h.resize(1);
  t.mock.timers.tick(200);
  assert.deepEqual(calls, []);
  h.resize(100);
  t.mock.timers.tick(50);
  h.resize(200);
  t.mock.timers.tick(50);
  assert.deepEqual(calls, [100, 200]);
  h.resize(1);
  t.mock.timers.tick(200);
  assert.deepEqual(calls, [100, 200]);
});
