import assert from "node:assert/strict";
import type { TestContext } from "node:test";
import { createDomRenderer, dispatchDomEvent, flushEffects, installDomEnvironment } from "./renderReactDom";

export async function setupTransferCenter(t: TestContext) {
  const env = installDomEnvironment();
  const previous = new Map<string, PropertyDescriptor | undefined>();
  const globals = {
    MutationObserver: env.window.MutationObserver,
    NodeFilter: env.window.NodeFilter,
    HTMLInputElement: env.window.HTMLInputElement,
    Element: env.window.Element,
    requestAnimationFrame: (callback: FrameRequestCallback) => setTimeout(() => callback(Date.now()), 0),
    cancelAnimationFrame: clearTimeout,
  };
  for (const [key, value] of Object.entries(globals)) {
    previous.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value });
  }
  Object.defineProperties(env.window.HTMLElement.prototype, {
    offsetWidth: { configurable: true, get: () => 460 },
    offsetHeight: {
      configurable: true,
      get() {
        if (this.dataset.section === "global-sftp-transfer-list") return 460;
        if (this.dataset.section === "global-sftp-transfer-child-list") return 192;
        return 112;
      },
    },
  });

  const renderer = await createDomRenderer(env.document);
  t.after(async () => {
    try {
      await renderer.unmount();
      // Radix 在下一轮定时器中派发卸载焦点事件，期间需要保留同一个 DOM 的 Event。
      await new Promise(resolve => setTimeout(resolve, 0));
    } finally {
      for (const [key, descriptor] of previous) {
        if (descriptor) Object.defineProperty(globalThis, key, descriptor);
        else Reflect.deleteProperty(globalThis, key);
      }
      env.cleanup();
    }
  });

  const { I18nProvider } = await import("../../application/i18n/I18nProvider");
  const { sftpTransferCenterStore: store } = await import("../../application/state/sftpTransferCenterStore");
  const { GlobalSftpTransferCenter } = await import("../GlobalSftpTransferCenter");
  const { TooltipProvider } = await import("../ui/tooltip");
  const render = () => renderer.render(
    <I18nProvider locale="en"><TooltipProvider><GlobalSftpTransferCenter /></TooltipProvider></I18nProvider>,
  );
  const click = async (selector: string) => {
    const node = env.document.querySelector(selector);
    assert.ok(node, selector);
    await dispatchDomEvent(node, new env.window.MouseEvent("click", { bubbles: true }));
    await flushEffects();
  };
  return { env, store, render, click };
}
