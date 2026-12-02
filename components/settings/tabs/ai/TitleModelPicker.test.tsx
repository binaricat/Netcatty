import assert from "node:assert/strict";
import test from "node:test";
import React from "react";

import { getLoadedLocaleMessages, loadLocaleMessages } from "../../../../application/i18n/messages.ts";
import type { ProviderConfig } from "../../../../infrastructure/ai/types.ts";
import { createDomRenderer, dispatchDomEvent, installDomEnvironment } from "../../../test-support/renderReactDom.tsx";
import {
  buildTitleModelPickerViewModel,
  TITLE_MODEL_INHERIT_VALUE,
} from "./titleModelPickerViewModel.ts";

await loadLocaleMessages("en");
const enMessages = getLoadedLocaleMessages("en")!;
const t = (key: string) => {
  const hit = enMessages[key as keyof typeof enMessages];
  return typeof hit === "string" ? hit : key;
};

const firstProvider: ProviderConfig = {
  id: "p-first",
  providerId: "openai",
  name: "DeepSeek Cheap",
  enabled: true,
  defaultModel: "deepseek-chat",
};

const cattyProvider: ProviderConfig = {
  id: "p-catty",
  providerId: "anthropic",
  name: "Claude Main",
  enabled: true,
  defaultModel: "claude-sonnet-4",
};

const disabledProvider: ProviderConfig = {
  id: "p-off",
  providerId: "openai",
  name: "Disabled Provider",
  enabled: false,
  defaultModel: "gpt-4o-mini",
};

const customEmptyProvider: ProviderConfig = {
  id: "p-custom-empty",
  providerId: "custom",
  name: "Custom Empty",
  enabled: true,
  defaultModel: "",
};

function installRadixGlobals(dom: ReturnType<typeof installDomEnvironment>) {
  const globalAsRecord = globalThis as Record<string, unknown>;
  const saved = new Map<string, { existed: boolean; value: unknown }>();
  const setGlobal = (key: string, value: unknown) => {
    saved.set(key, { existed: Object.prototype.hasOwnProperty.call(globalAsRecord, key), value: globalAsRecord[key] });
    globalAsRecord[key] = value;
  };
  for (const key of [
    "MutationObserver", "NodeFilter", "Element", "HTMLElement", "HTMLInputElement",
    "HTMLTextAreaElement", "HTMLButtonElement", "HTMLAnchorElement", "HTMLSelectElement",
    "DocumentFragment", "Text", "CharacterData", "ShadowRoot", "SVGElement", "DOMRect",
  ] as const) {
    const winValue = (dom.window as unknown as Record<string, unknown>)[key];
    if (globalAsRecord[key] == null && winValue != null) setGlobal(key, winValue);
  }
  if (globalAsRecord.PointerEvent == null) setGlobal("PointerEvent", dom.window.MouseEvent);
  if (globalAsRecord.ResizeObserver == null) {
    setGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
  }
  if (globalAsRecord.requestAnimationFrame == null) {
    setGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => setTimeout(() => cb(Date.now()), 0));
  }
  if (globalAsRecord.cancelAnimationFrame == null) {
    setGlobal("cancelAnimationFrame", (id: ReturnType<typeof setTimeout>) => clearTimeout(id));
  }
  const proto = dom.window.HTMLElement.prototype as unknown as Record<string, unknown>;
  if (typeof proto.hasPointerCapture !== "function") proto.hasPointerCapture = () => false;
  if (typeof proto.releasePointerCapture !== "function") proto.releasePointerCapture = () => {};
  if (typeof proto.setPointerCapture !== "function") proto.setPointerCapture = () => {};
  if (typeof proto.scrollIntoView !== "function") proto.scrollIntoView = () => {};

  return () => {
    for (const [key, entry] of saved) {
      if (entry.existed) globalAsRecord[key] = entry.value;
      else delete globalAsRecord[key];
    }
  };
}

test("null titleModel represents 'Use current Catty model' and reflects Catty's effective model instead of providers[0]", () => {
  const vm = buildTitleModelPickerViewModel({
    providers: [firstProvider, cattyProvider],
    activeProviderId: firstProvider.id,
    activeModelId: "deepseek-chat",
    agentProviderMap: { catty: cattyProvider.id },
    agentModelMap: { catty: "claude-opus-4" },
    value: null,
    t,
  });

  assert.equal(vm.mode, "inherit");
  assert.equal(vm.providerSelectValue, TITLE_MODEL_INHERIT_VALUE);
  assert.equal(vm.providerOptions[0].value, TITLE_MODEL_INHERIT_VALUE);
  assert.equal(vm.providerOptions[0].label, t("ai.chatHistory.titleModel.useCurrentCatty"));
  assert.equal(vm.inheritedLabel, "Claude Main · claude-opus-4");
});

test("explicit disabled or missing titleModel stays visible as unavailable rather than pretending to inherit", () => {
  const vm = buildTitleModelPickerViewModel({
    providers: [firstProvider, disabledProvider],
    activeProviderId: firstProvider.id,
    activeModelId: "deepseek-chat",
    agentProviderMap: {},
    agentModelMap: {},
    value: { providerId: disabledProvider.id, modelId: "gpt-4o-mini" },
    t,
  });

  assert.equal(vm.mode, "explicit");
  assert.equal(vm.providerSelectValue, disabledProvider.id);
  const unavailable = vm.providerOptions.find((opt) => opt.value === disabledProvider.id);
  assert.ok(unavailable?.disabled);
  assert.match(unavailable?.label ?? "", /Unavailable/);
});

test("TitleModelPicker lets user pick providers[0] from inherit mode, revert to null, and avoids saving empty modelId", async () => {
  const dom = installDomEnvironment();
  const restoreGlobals = installRadixGlobals(dom);
  try {
    const { TitleModelPicker } = await import("./TitleModelPicker.tsx");
    const changes: Array<{ providerId: string; modelId: string } | null> = [];
    const renderer = await createDomRenderer(dom.document);

    const renderPicker = async (value: { providerId: string; modelId: string } | null) => {
      await renderer.render(
        <TitleModelPicker
          providers={[firstProvider, cattyProvider, customEmptyProvider]}
          activeProviderId={cattyProvider.id}
          activeModelId="claude-sonnet-4"
          agentProviderMap={{ catty: cattyProvider.id }}
          agentModelMap={{ catty: "claude-opus-4" }}
          value={value}
          onChange={(next) => changes.push(next)}
          t={t}
        />,
      );
    };

    await renderPicker(null);
    const inheritedSummary = renderer.container.querySelector('[data-section="ai-title-model-inherited"]');
    assert.equal(inheritedSummary?.textContent, "Claude Main · claude-opus-4");

    // Open provider select and choose providers[0] ("DeepSeek Cheap").
    const triggers = renderer.container.querySelectorAll<HTMLElement>('[role="combobox"]');
    assert.equal(triggers.length, 1, "model picker hidden while inheriting Catty model");
    assert.ok((triggers[0].textContent ?? "").includes(t("ai.chatHistory.titleModel.useCurrentCatty")));

    await dispatchDomEvent(triggers[0], new dom.window.KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await new Promise((r) => setTimeout(r, 30));
    const options = Array.from(dom.document.body.querySelectorAll<HTMLElement>('[role="option"]'));
    const deepseekOption = options.find((el) => (el.textContent ?? "").includes("DeepSeek Cheap"));
    assert.ok(deepseekOption);
    await dispatchDomEvent(deepseekOption, new dom.window.MouseEvent("click", { bubbles: true }));
    await new Promise((r) => setTimeout(r, 30));
    assert.deepEqual(changes, [{ providerId: "p-first", modelId: "deepseek-chat" }]);

    // Re-render with an explicit custom modelId not in seed catalog -> still renders its label.
    await renderPicker({ providerId: "p-first", modelId: "custom-tiny-model" });
    const triggersExplicit = renderer.container.querySelectorAll<HTMLElement>('[role="combobox"]');
    assert.equal(triggersExplicit.length, 2);
    assert.ok((triggersExplicit[1].textContent ?? "").includes("custom-tiny-model"));

    // Selecting a provider with no defaultModel/seed models does not persist empty modelId.
    await dispatchDomEvent(triggersExplicit[0], new dom.window.KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await new Promise((r) => setTimeout(r, 30));
    const emptyOpt = Array.from(dom.document.body.querySelectorAll<HTMLElement>('[role="option"]'))
      .find((el) => (el.textContent ?? "").includes("Custom Empty"));
    assert.ok(emptyOpt);
    await dispatchDomEvent(emptyOpt, new dom.window.MouseEvent("click", { bubbles: true }));
    await new Promise((r) => setTimeout(r, 30));
    assert.equal(changes.length, 1, "does not persist incomplete { providerId, modelId: '' }");

    // Reverting to "Use current Catty model" emits null.
    const triggersAfterPending = renderer.container.querySelectorAll<HTMLElement>('[role="combobox"]');
    await dispatchDomEvent(triggersAfterPending[0], new dom.window.KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await new Promise((r) => setTimeout(r, 30));
    const inheritOpt = Array.from(dom.document.body.querySelectorAll<HTMLElement>('[role="option"]'))
      .find((el) => (el.textContent ?? "").includes(t("ai.chatHistory.titleModel.useCurrentCatty")));
    assert.ok(inheritOpt);
    await dispatchDomEvent(inheritOpt, new dom.window.MouseEvent("click", { bubbles: true }));
    await new Promise((r) => setTimeout(r, 30));
    assert.equal(changes.at(-1), null);
  } finally {
    restoreGlobals();
    dom.cleanup();
  }
});
