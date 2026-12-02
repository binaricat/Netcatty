import test from "node:test";
import assert from "node:assert/strict";
import { JSDOM } from "jsdom";
import type { Terminal as XTerm } from "@xterm/xterm";
import { GhostTextAddon } from "./GhostTextAddon.ts";
import { getXTermCellDimensions, invalidateCellDimensionCache } from "./xtermUtils.ts";
import {
  keepImeCommittedTextThroughModifierKeyDowns,
  keepLateImeTextInsert,
} from "../runtime/imeModifierKeyDownSeenGuard.ts";

test("autocomplete on a disposed renderer does not double-send a key (#4539)", async () => {
  const dom = new JSDOM("<!doctype html><html><body></body></html>", {
    url: "http://localhost/",
    pretendToBeVisual: true,
  });
  const win = dom.window;
  win.matchMedia = () => ({
    matches: false, media: "", onchange: null,
    addEventListener() {}, removeEventListener() {},
    addListener() {}, removeListener() {}, dispatchEvent: () => false,
  });
  win.HTMLCanvasElement.prototype.getContext = () => ({
    font: "10px monospace", measureText: () => ({ width: 8 }),
  }) as unknown as CanvasRenderingContext2D;
  const globals = {
    window: win, document: win.document, HTMLElement: win.HTMLElement,
    HTMLTextAreaElement: win.HTMLTextAreaElement, Node: win.Node,
    Element: win.Element, getComputedStyle: win.getComputedStyle.bind(win),
  };
  const previousGlobals = Object.fromEntries(
    Object.keys(globals).map((key) => [key, Object.getOwnPropertyDescriptor(globalThis, key)]),
  );
  Object.assign(globalThis, globals);
  const errors: unknown[] = [];
  win.addEventListener("error", (event) => {
    errors.push(event.error);
    event.preventDefault();
  });
  let oldTerm: XTerm | undefined;
  let liveTerm: XTerm | undefined;
  const ghost = new GhostTextAddon();
  try {
    const imported = await import("@xterm/xterm");
    const Terminal = (imported as { default?: { Terminal: typeof imported.Terminal } }).default?.Terminal
      ?? imported.Terminal;
    const openTerminal = () => {
      const parent = win.document.createElement("div");
      win.document.body.appendChild(parent);
      const term = new Terminal({ cols: 80, rows: 24, cursorBlink: false });
      keepImeCommittedTextThroughModifierKeyDowns(term);
      keepLateImeTextInsert(term);
      term.open(parent);
      return term;
    };
    oldTerm = openTerminal();
    ghost.activate(oldTerm);
    // Runtime replacement leaves the separately activated autocomplete addon
    // holding the old terminal, whose RenderService still exists after dispose.
    oldTerm.dispose();
    liveTerm = openTerminal();
    const sent: string[] = [];
    liveTerm.onData((data) => {
      // Match createXTermRuntime: write first, then notify autocomplete.
      sent.push(data);
      ghost.applyKeystroke(data);
    });
    const textarea = liveTerm.textarea!;
    const cancelled: boolean[] = [];
    const typeKey = (key: string) => {
      const keyCode = key.toUpperCase().charCodeAt(0);
      const keydown = new win.KeyboardEvent("keydown", {
        key, code: `Key${key.toUpperCase()}`, keyCode,
        bubbles: true, cancelable: true,
      });
      textarea.dispatchEvent(keydown);
      cancelled.push(keydown.defaultPrevented);
      // JSDOM does not perform native keyboard default actions. Deliver the
      // browser's keypress/input sequence only when keydown was not cancelled.
      if (!keydown.defaultPrevented) {
        textarea.dispatchEvent(new win.KeyboardEvent("keypress", {
          key, charCode: key.charCodeAt(0), keyCode: key.charCodeAt(0),
          bubbles: true, cancelable: true,
        }));
        for (const type of ["beforeinput", "input"]) {
          textarea.dispatchEvent(new win.InputEvent(type, {
            data: key, inputType: "insertText", composed: true, bubbles: true,
          }));
        }
      }
      textarea.dispatchEvent(new win.KeyboardEvent("keyup", { key, keyCode, bubbles: true }));
    };
    typeKey("a");
    // The first suggestion arrives asynchronously, as in the reporter's trace.
    await Promise.resolve().then(() => ghost.show("apt update -y", "a")).catch((error) => errors.push(error));
    typeKey("p");
    typeKey("t");
    assert.equal(sent.join(""), "apt", "one PTY write per physical key");
    assert.deepEqual(cancelled, [true, true, true]);
    assert.deepEqual(errors, []);
    // With no cached size, the absent renderer also reaches the DOM fallback.
    invalidateCellDimensionCache();
    assert.deepEqual(getXTermCellDimensions(oldTerm), { width: 8, height: 16 });
  } finally {
    ghost.dispose();
    liveTerm?.dispose();
    oldTerm?.dispose();
    dom.window.close();
    invalidateCellDimensionCache();
    for (const [key, descriptor] of Object.entries(previousGlobals)) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
  }
});
