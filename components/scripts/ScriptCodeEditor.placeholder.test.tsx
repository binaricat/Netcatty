import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';
import test from 'node:test';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

// Mark Monaco's output so a separately positioned hint cannot pass the test.
const monacoStub = `
  export const loader = { config() {} };
  export const useMonaco = () => null;
  export default function Editor({ options }) {
    return 'monaco:' + options.placeholder;
  }
`;
const hooks = registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === '@monaco-editor/react') {
      return { url: `data:text/javascript,${encodeURIComponent(monacoStub)}`, shortCircuit: true };
    }
    return nextResolve(specifier, context);
  },
});
const { ScriptCodeEditor } = await import('./ScriptCodeEditor.tsx');
hooks.deregister();

for (const mode of ['inline', 'dialog']) {
  test(`${mode} script placeholder shares Monaco's text origin with the caret`, () => {
    const markup = renderToStaticMarkup(
      <ScriptCodeEditor
        language="shell"
        value=""
        onChange={() => {}}
        fill
        autoFocus={mode === 'dialog'}
        tabFocusMode={mode === 'inline'}
        placeholder="ls -l"
      />,
    );
    assert.match(markup, /monaco:ls -l/);
    assert.equal(markup.match(/ls -l/g)?.length, 1);
  });
}
