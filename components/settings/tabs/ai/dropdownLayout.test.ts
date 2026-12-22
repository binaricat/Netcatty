import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import { ADD_PROVIDER_MODAL_CONTENT_CLASS } from "./AddProviderModal.tsx";
import { getModelSuggestionClassName, getModelSuggestionsPresentation } from "./ModelSelector.tsx";

const modelSelectorSource = readFileSync(new URL("./ModelSelector.tsx", import.meta.url), "utf8");

test("add provider modal stays viewport-bounded and responsive", () => {
  assert.match(ADD_PROVIDER_MODAL_CONTENT_CLASS, /max-w-\[760px\]/);
  assert.match(ADD_PROVIDER_MODAL_CONTENT_CLASS, /w-\[calc\(100vw-2rem\)\]/);
  assert.match(ADD_PROVIDER_MODAL_CONTENT_CLASS, /overflow-hidden/);
});

test("preset model suggestions stay visible while remote models are loading", () => {
  assert.deepEqual(
    getModelSuggestionsPresentation({
      suggestionsLength: 2,
      isLoading: true,
      error: null,
      hasFetched: false,
      hasPresetModels: true,
    }),
    { showSuggestions: true, emptyState: null, footerState: "loading" },
  );
});

test("preset model suggestions stay visible when remote model discovery fails", () => {
  assert.deepEqual(
    getModelSuggestionsPresentation({
      suggestionsLength: 2,
      isLoading: false,
      error: "Failed to fetch models",
      hasFetched: false,
      hasPresetModels: true,
    }),
    { showSuggestions: true, emptyState: null, footerState: "error" },
  );
});

test("selected model suggestions use the matching accent foreground", () => {
  assert.match(getModelSuggestionClassName(true), /bg-accent/);
  assert.match(getModelSuggestionClassName(true), /text-accent-foreground/);
  assert.match(getModelSuggestionClassName(false), /hover:text-accent-foreground/);
  assert.match(modelSelectorSource, /<Check size=\{12\} className="text-accent-foreground shrink-0" \/>/);
});
