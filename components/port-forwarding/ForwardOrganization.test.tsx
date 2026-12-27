import assert from "node:assert/strict";
import test from "node:test";
import React, { useState } from "react";
import { I18nProvider } from "../../application/i18n/I18nProvider";
import { createDomRenderer, installDomEnvironment, runWithAct } from "../test-support/renderReactDom";

test("tag suggestions retain focus and reopening a rule resets unsaved tags", async () => {
  const env = installDomEnvironment();
  const renderer = await createDomRenderer(env.document);
  const { OrganizationFields } = await import("./ForwardOrganization");
  const saved = ["database"];
  const library = { groups: [], tags: ["database", "local", "staging"] };
  let reset!: () => void;
  function Editor() {
    const [tags, setTags] = useState(saved);
    reset = () => setTags(saved);
    return (
      <I18nProvider locale="en">
        <OrganizationFields library={library} draft={{ tags }} onChange={patch => setTags(patch.tags!)} />
        <output>{tags.join("|")}</output>
      </I18nProvider>
    );
  }
  try {
    await renderer.render(<Editor />);
    const input = renderer.container.querySelector("input")!;
    await runWithAct(() => input.focus());
    await runWithAct(() => {
      input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
    assert.equal(input.value, "database, ");
    const suggestion = renderer.container.querySelector("button")!;
    assert.equal(suggestion.textContent, "local");
    await runWithAct(() => suggestion.focus());
    assert.equal(env.document.activeElement, suggestion);
    await runWithAct(() => suggestion.click());
    assert.equal(env.document.activeElement, input);
    assert.equal(input.value, "database, local, ");
    assert.equal(renderer.container.querySelector("output")?.textContent, "database|local");
    assert.equal(renderer.container.querySelector("button")?.textContent, "staging");
    await runWithAct(() => renderer.container.querySelector("select")!.focus());
    assert.equal(renderer.container.querySelector("button"), null);

    // Re-select the saved rule without unmounting its editor.
    await runWithAct(reset);
    assert.equal(input.value, "database");
    assert.equal(renderer.container.querySelector("output")?.textContent, "database");
  } finally {
    await renderer.unmount();
    env.cleanup();
  }
});
