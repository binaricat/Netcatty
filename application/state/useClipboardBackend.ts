import { useCallback } from "react";
import { netcattyBridge } from "../../infrastructure/services/netcattyBridge";

export const useClipboardBackend = () => {
  const readClipboardText = useCallback(async (): Promise<string> => {
    const bridge = netcattyBridge.get();
    if (!bridge?.readClipboardText) throw new Error("clipboard bridge unavailable");

    const text = await bridge.readClipboardText();
    return typeof text === "string" ? text : "";
  }, []);

  const writeClipboardText = useCallback(async (text: string): Promise<boolean> => {
    const bridge = netcattyBridge.get();
    if (!bridge?.writeClipboardText) return false;
    return await bridge.writeClipboardText(text) === true;
  }, []);

  const readClipboardImagePng = useCallback(async (): Promise<Uint8Array | null> => {
    const bridge = netcattyBridge.get();
    if (bridge?.readClipboardImagePng) return await bridge.readClipboardImagePng();

    // Browser fallback when the native clipboard bridge is unavailable.
    const items = await navigator.clipboard?.read();
    for (const item of items ?? []) {
      if (!item.types.includes("image/png")) continue;
      const blob = await item.getType("image/png");
      return new Uint8Array(await blob.arrayBuffer());
    }
    return null;
  }, []);

  return { readClipboardText, writeClipboardText, readClipboardImagePng };
};

export interface ClipboardTextWriteDeps {
  writeBridgeClipboardText?: (text: string) => Promise<boolean> | boolean;
  writeNavigatorClipboardText?: (text: string) => Promise<void>;
}

/**
 * Writes text to the system clipboard, preferring Electron's main-process
 * clipboard bridge when available. Chromium's `navigator.clipboard.writeText()`
 * rejects with `NotAllowedError` whenever the window briefly loses focus (for
 * example when Windows floating selection toolbars such as Doubao appear on
 * mouse-up during copy-on-select, #4483, #4818). Falls back to
 * `navigator.clipboard.writeText()` when the native bridge is absent or fails.
 */
export async function writeClipboardTextWithFallback(
  text: string,
  deps?: ClipboardTextWriteDeps,
): Promise<boolean> {
  if (typeof text !== "string") return false;

  const bridgeWrite = deps?.writeBridgeClipboardText
    ?? netcattyBridge.get()?.writeClipboardText;
  if (typeof bridgeWrite === "function") {
    try {
      if ((await bridgeWrite(text)) === true) {
        return true;
      }
    } catch {
      // Fall back to navigator.clipboard below.
    }
  }

  const navWrite = deps?.writeNavigatorClipboardText
    ?? (typeof navigator !== "undefined" && typeof navigator.clipboard?.writeText === "function"
      ? (value: string) => navigator.clipboard.writeText(value)
      : undefined);
  if (typeof navWrite === "function") {
    try {
      await navWrite(text);
      return true;
    } catch {
      return false;
    }
  }

  return false;
}
