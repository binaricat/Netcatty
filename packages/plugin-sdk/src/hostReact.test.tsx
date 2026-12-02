import assert from 'node:assert/strict';
import test from 'node:test';
import type { JsonValue, HostDrawnViewMessage } from '@netcatty/plugin-contract';
import { JSDOM } from 'jsdom';

test('ordinary React view renders data updates and responds to its own forwarded clicks', async () => {
  const dom = new JSDOM('<!doctype html><body></body>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLSelectElement', 'HTMLFormElement', 'Node', 'MutationObserver', 'Event', 'MouseEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });
  const { act, useState } = await import('react');
  const { registerHostReactView } = await import('./hostReact.js');
  let receive: (value: JsonValue) => void = () => {};
  const messages: Array<Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>> = [];
  const views = { onDidReceiveMessage(_id: string, listener: (value: JsonValue) => void) { receive = listener; return { dispose() {} }; },
    postMessage(_id: string, value: JsonValue) { messages.push(value as unknown as Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>); }, getState: async () => undefined, setState: async () => {} };
  let submissions = 0; let selected: string[] = [];
  function Example() {
    const [count, setCount] = useState(0); const [name, setName] = useState('');
    return <div>
      <input value={name} onChange={(event) => setName(event.currentTarget.value)} />
      <button className="my-button" onClick={() => setCount(value => value + 1)}>Count {count} {name}</button>
      <form onSubmit={event => { event.preventDefault(); submissions++; }}>
        <button type="submit">Submit</button>
        <select multiple onChange={event => { selected = [...event.currentTarget.selectedOptions].map(option => option.value); }}>
          <option value="a">A</option><option value="b">B</option><option value="c">C</option>
        </select>
      </form>
    </div>;
  }
  const registration = registerHostReactView(views, 'com.example.view', () => <Example />, '.my-button{display:grid}');
  try {
    await act(async () => { receive({ kind: 'host-ui.open', instanceId: 'i1' }); await new Promise((resolve) => setTimeout(resolve, 20)); });
    assert.equal(messages[0].sequence, 1);
    assert.ok(messages[0].mutations.length > 0, 'first update must contain the atomic initial React tree without a blank frame');
    const first = messages[0]; assert.equal(first.kind, 'host-ui.update');
    const mountRootNode = (first.mutations[0] as unknown[])[2] as { children: Array<{ children: Array<{ id: string; element: string; attributes: Record<string, string> }> }> };
    const container = mountRootNode.children[0]; const input = container.children[0]; const button = container.children[1]; assert.equal(button.element, 'button');
    await act(async () => { receive({ kind: 'host-ui.event', instanceId: 'i1', event: { type: 'input', nodeId: input.id, value: 'Catty' } }); await new Promise((resolve) => setTimeout(resolve, 20)); });
    assert.match(JSON.stringify(messages.at(-1)), /Catty/); assert.equal(button.attributes.class, 'my-button');
    await act(async () => { receive({ kind: 'host-ui.event', instanceId: 'i1', event: { type: 'click', nodeId: button.id } }); await new Promise((resolve) => setTimeout(resolve, 20)); });
    assert.match(JSON.stringify(messages.at(-1)), /"1"/); assert.ok(messages.at(-1)!.sequence >= 2);
    const form = container.children[2] as unknown as { id: string; children: Array<{ id: string }> };
    await act(async () => {
      receive({ kind: 'host-ui.event', instanceId: 'i1', event: { type: 'click', nodeId: form.children[0].id } });
      receive({ kind: 'host-ui.event', instanceId: 'i1', event: { type: 'submit', nodeId: form.id } });
      receive({ kind: 'host-ui.event', instanceId: 'i1', event: { type: 'change', nodeId: form.children[1].id, values: ['a', 'c'] } });
    });
    assert.equal(submissions, 1, 'forwarded click and host submit must not submit twice');
    assert.deepEqual(selected, ['a', 'c'], 'multiple selection reaches ordinary React handlers');
    await act(async () => { receive({ kind: 'host-ui.close', instanceId: 'i1' }); });
    assert.equal(document.querySelector('button'), null);
  } finally {
    registration.dispose();
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT'); dom.window.close();
  }
});

test('hostDom eliminates polling intervals and syncs async programmatic form-control mutations', async () => {
  const dom = new JSDOM('<!doctype html><body></body>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLSelectElement', 'HTMLOptionElement', 'HTMLFormElement', 'Node', 'MutationObserver', 'Event', 'MouseEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });

  const origInputValue = Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value');
  const origInputChecked = Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'checked');
  const origTextareaValue = Object.getOwnPropertyDescriptor(dom.window.HTMLTextAreaElement.prototype, 'value');
  const origSelectValue = Object.getOwnPropertyDescriptor(dom.window.HTMLSelectElement.prototype, 'value');
  const origOptionSelected = Object.getOwnPropertyDescriptor(dom.window.HTMLOptionElement.prototype, 'selected');

  const originalSetInterval = globalThis.setInterval;
  let intervalCalls = 0;
  globalThis.setInterval = ((...args: Parameters<typeof setInterval>) => {
    intervalCalls++;
    return originalSetInterval(...args);
  }) as typeof setInterval;

  const { act, useEffect, useState } = await import('react');
  const { registerHostReactView } = await import('./hostReact.js');
  const { registerHostDomView } = await import('./hostDom.js');

  let receive: (value: JsonValue) => void = () => {};
  const messages: Array<Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>> = [];
  const views = {
    onDidReceiveMessage(_id: string, listener: (value: JsonValue) => void) { receive = listener; return { dispose() {} }; },
    postMessage(_id: string, value: JsonValue) { messages.push(value as unknown as Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>); },
    getState: async () => undefined,
    setState: async () => {},
  };

  function AsyncControls() {
    const [text, setText] = useState('init');
    const [checked, setChecked] = useState(false);
    const [notes, setNotes] = useState('start');
    const [choice, setChoice] = useState('a');
    useEffect(() => {
      const timer = setTimeout(() => {
        setText('async-value');
        setChecked(true);
        setNotes('async-notes');
        setChoice('b');
      }, 10);
      return () => clearTimeout(timer);
    }, []);
    return <div>
      <input type="text" value={text} onChange={(event) => setText(event.currentTarget.value)} />
      <input type="checkbox" checked={checked} onChange={(event) => setChecked(event.currentTarget.checked)} />
      <textarea value={notes} onChange={(event) => setNotes(event.currentTarget.value)} />
      <select value={choice} onChange={(event) => setChoice(event.currentTarget.value)}>
        <option value="a">A</option>
        <option value="b">B</option>
      </select>
    </div>;
  }

  let receiveSecond: (value: JsonValue) => void = () => {};
  const secondMessages: Array<Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>> = [];
  const secondViews = {
    onDidReceiveMessage(_id: string, listener: (value: JsonValue) => void) { receiveSecond = listener; return { dispose() {} }; },
    postMessage(_id: string, value: JsonValue) { secondMessages.push(value as unknown as Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>); },
    getState: async () => undefined,
    setState: async () => {},
  };
  let secondInput: HTMLInputElement | null = null;
  let secondOption: HTMLOptionElement | null = null;

  const registration = registerHostReactView(views, 'com.example.async', () => <AsyncControls />);
  const secondRegistration = registerHostDomView(secondViews, 'com.example.second', (container) => {
    secondInput = document.createElement('input');
    secondInput.value = 'v1';
    const select = document.createElement('select');
    select.multiple = true;
    secondOption = document.createElement('option');
    secondOption.value = 'opt1';
    select.appendChild(secondOption);
    container.appendChild(secondInput);
    container.appendChild(select);
  });

  try {
    await act(async () => {
      receive({ kind: 'host-ui.open', instanceId: 'async-1' });
      receiveSecond({ kind: 'host-ui.open', instanceId: 'second-1' });
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 40));
    });

    assert.equal(intervalCalls, 0, 'must not install a polling setInterval');
    const serialized = JSON.stringify(messages);
    assert.match(serialized, /"async-value"/, 'async controlled input.value must sync');
    assert.match(serialized, /"checked",""/, 'async controlled checkbox.checked must sync');
    assert.match(serialized, /"async-notes"/, 'async controlled textarea.value must sync');
    assert.match(serialized, /"value","b"/, 'async controlled select.value must sync');

    // Idle period must emit zero messages.
    const countAfterSync = messages.length;
    await new Promise((resolve) => setTimeout(resolve, 120));
    assert.equal(messages.length, countAfterSync, 'idle view must emit zero polling updates');

    // Closing the first view must keep prototype interception active for the second view.
    await act(async () => { receive({ kind: 'host-ui.close', instanceId: 'async-1' }); });
    const secondCountBefore = secondMessages.length;
    secondInput!.value = 'v2-after-close';
    secondOption!.selected = true;
    await new Promise((resolve) => setTimeout(resolve, 10));
    assert.ok(secondMessages.length > secondCountBefore, 'second view still receives programmatic updates');
    const secondPayload = JSON.stringify(secondMessages.slice(secondCountBefore));
    assert.match(secondPayload, /"v2-after-close"/);
    assert.match(secondPayload, /"selected",""/);

    // Closing the last view must restore original prototype property descriptors.
    receiveSecond({ kind: 'host-ui.close', instanceId: 'second-1' });
    assert.equal(Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value')?.set, origInputValue?.set);
    assert.equal(Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'checked')?.set, origInputChecked?.set);
    assert.equal(Object.getOwnPropertyDescriptor(dom.window.HTMLTextAreaElement.prototype, 'value')?.set, origTextareaValue?.set);
    assert.equal(Object.getOwnPropertyDescriptor(dom.window.HTMLSelectElement.prototype, 'value')?.set, origSelectValue?.set);
    assert.equal(Object.getOwnPropertyDescriptor(dom.window.HTMLOptionElement.prototype, 'selected')?.set, origOptionSelected?.set);
  } finally {
    globalThis.setInterval = originalSetInterval;
    registration.dispose();
    secondRegistration.dispose();
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT'); dom.window.close();
  }
});

test('hostDom maintains O(1) element index across recursive subtree additions and removals', async () => {
  const dom = new JSDOM('<!doctype html><body></body>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLSelectElement', 'HTMLOptionElement', 'HTMLFormElement', 'Node', 'MutationObserver', 'Event', 'MouseEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }

  const { remoteId } = await import('@remote-dom/core/elements');
  const { registerHostDomView } = await import('./hostDom.js');

  let receive: (value: JsonValue) => void = () => {};
  const messages: Array<Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>> = [];
  const views = {
    onDidReceiveMessage(_id: string, listener: (value: JsonValue) => void) { receive = listener; return { dispose() {} }; },
    postMessage(_id: string, value: JsonValue) { messages.push(value as unknown as Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>); },
    getState: async () => undefined,
    setState: async () => {},
  };

  let clicks = 0;
  let rootRef: HTMLElement | null = null;
  let wrapper: HTMLDivElement | null = null;
  let nestedButton: HTMLButtonElement | null = null;

  const registration = registerHostDomView(views, 'com.example.index', (container) => {
    rootRef = container;
    wrapper = document.createElement('div');
    const section = document.createElement('section');
    nestedButton = document.createElement('button');
    nestedButton.textContent = 'Deep';
    nestedButton.addEventListener('click', () => { clicks++; });
    section.appendChild(nestedButton);
    wrapper.appendChild(section);
    container.appendChild(wrapper);
  });

  try {
    receive({ kind: 'host-ui.open', instanceId: 'idx-1' });
    await new Promise((resolve) => setTimeout(resolve, 10));

    const buttonId = remoteId(nestedButton!);
    const origQsa = dom.window.Element.prototype.querySelectorAll;
    let qsaCallsDuringEvent = 0;
    dom.window.Element.prototype.querySelectorAll = function (selector: string) {
      qsaCallsDuringEvent++;
      return origQsa.call(this, selector);
    };
    try {
      receive({ kind: 'host-ui.event', instanceId: 'idx-1', event: { eventId: 1, type: 'click', nodeId: buttonId } });
      await new Promise((resolve) => setTimeout(resolve, 10));
    } finally {
      dom.window.Element.prototype.querySelectorAll = origQsa;
    }

    assert.equal(clicks, 1, 'deeply nested button must be found in O(1) map');
    assert.equal(qsaCallsDuringEvent, 0, 'sendEvent must not scan DOM with querySelectorAll');
    assert.equal(messages.at(-1)?.acknowledgedEvent, 1, 'eventId must be acknowledged');

    // Remove the outer wrapper; its nested descendants must be evicted from the map.
    rootRef!.removeChild(wrapper!);
    await new Promise((resolve) => setTimeout(resolve, 10));
    receive({ kind: 'host-ui.event', instanceId: 'idx-1', event: { eventId: 2, type: 'click', nodeId: buttonId } });
    await new Promise((resolve) => setTimeout(resolve, 10));
    assert.equal(clicks, 1, 'removed nested button must no longer receive events');
    assert.equal(messages.at(-1)?.acknowledgedEvent, 2, 'eventId must still be acknowledged when target was removed');
  } finally {
    registration.dispose();
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    dom.window.close();
  }
});

test('hostDom delivers structural insertion before control property updates in the same task', async () => {
  const dom = new JSDOM('<!doctype html><body></body>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLSelectElement', 'HTMLOptionElement', 'HTMLFormElement', 'Node', 'MutationObserver', 'Event', 'MouseEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }

  const { remoteId } = await import('@remote-dom/core/elements');
  const { registerHostDomView } = await import('./hostDom.js');

  let receive: (value: JsonValue) => void = () => {};
  const messages: Array<Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>> = [];
  const views = {
    onDidReceiveMessage(_id: string, listener: (value: JsonValue) => void) { receive = listener; return { dispose() {} }; },
    postMessage(_id: string, value: JsonValue) { messages.push(value as unknown as Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>); },
    getState: async () => undefined,
    setState: async () => {},
  };

  let rootRef: HTMLElement | null = null;
  let existingInput: HTMLInputElement | null = null;

  const registration = registerHostDomView(views, 'com.example.order', (container) => {
    rootRef = container;
    existingInput = document.createElement('input');
    existingInput.value = 'initial';
    container.appendChild(existingInput);
  });

  try {
    receive({ kind: 'host-ui.open', instanceId: 'ord-1' });
    await new Promise((resolve) => setTimeout(resolve, 10));

    const countBefore = messages.length;
    // Mutate an existing input first (scheduling a control flush), then append a new input
    // with a programmatic value in the same synchronous task.
    existingInput!.value = 'updated';
    const newInput = document.createElement('input');
    newInput.value = 'new';
    rootRef!.appendChild(newInput);

    await new Promise((resolve) => setTimeout(resolve, 10));

    const newInputId = remoteId(newInput);
    const existingInputId = remoteId(existingInput!);
    const emittedMutations = messages.slice(countBefore).flatMap((m) => m.mutations as unknown[][]);

    const insertIndex = emittedMutations.findIndex(
      (record) => record[0] === 0 && typeof record[2] === 'object' && record[2] !== null && (record[2] as { id?: string }).id === newInputId,
    );
    const newPropIndex = emittedMutations.findIndex(
      (record) => record[0] === 3 && record[1] === newInputId && record[2] === 'value' && record[3] === 'new',
    );
    const existingPropIndex = emittedMutations.findIndex(
      (record) => record[0] === 3 && record[1] === existingInputId && record[2] === 'value' && record[3] === 'updated',
    );

    assert.notEqual(insertIndex, -1, 'new input structural insertion must be emitted');
    assert.notEqual(newPropIndex, -1, 'new input programmatic value must be emitted');
    assert.notEqual(existingPropIndex, -1, 'existing input updated value must be emitted');
    assert.ok(insertIndex < newPropIndex, `structural insertion (${insertIndex}) must precede control property update (${newPropIndex})`);
  } finally {
    registration.dispose();
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    dom.window.close();
  }
});

test('hostDom syncs valueAsNumber, valueAsDate, stepUp, stepDown, and setRangeText mutations', async () => {
  const dom = new JSDOM('<!doctype html><body></body>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLSelectElement', 'HTMLOptionElement', 'HTMLFormElement', 'Node', 'MutationObserver', 'Event', 'MouseEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }

  const origValueAsNumber = Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'valueAsNumber');
  const origValueAsDate = Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'valueAsDate');
  const origStepUp = Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'stepUp');
  const origStepDown = Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'stepDown');
  const origInputSetRangeText = Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'setRangeText');
  const origTextareaSetRangeText = Object.getOwnPropertyDescriptor(dom.window.HTMLTextAreaElement.prototype, 'setRangeText');

  const { registerHostDomView } = await import('./hostDom.js');

  let receive: (value: JsonValue) => void = () => {};
  const messages: Array<Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>> = [];
  const views = {
    onDidReceiveMessage(_id: string, listener: (value: JsonValue) => void) { receive = listener; return { dispose() {} }; },
    postMessage(_id: string, value: JsonValue) { messages.push(value as unknown as Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>); },
    getState: async () => undefined,
    setState: async () => {},
  };

  let numberInput: HTMLInputElement | null = null;
  let dateInput: HTMLInputElement | null = null;
  let textInput: HTMLInputElement | null = null;
  let textarea: HTMLTextAreaElement | null = null;

  const registration = registerHostDomView(views, 'com.example.native-mutators', (container) => {
    numberInput = document.createElement('input');
    numberInput.type = 'number';
    numberInput.value = '10';
    dateInput = document.createElement('input');
    dateInput.type = 'date';
    textInput = document.createElement('input');
    textInput.type = 'text';
    textInput.value = 'hello world';
    textarea = document.createElement('textarea');
    textarea.value = 'alpha beta';
    container.append(numberInput, dateInput, textInput, textarea);
  });

  try {
    receive({ kind: 'host-ui.open', instanceId: 'mut-1' });
    await new Promise((resolve) => setTimeout(resolve, 10));

    let before = messages.length;
    numberInput!.valueAsNumber = 42;
    await new Promise((resolve) => setTimeout(resolve, 10));
    assert.match(JSON.stringify(messages.slice(before)), /"value","42"/, 'valueAsNumber must trigger sync');

    before = messages.length;
    numberInput!.stepUp();
    await new Promise((resolve) => setTimeout(resolve, 10));
    assert.match(JSON.stringify(messages.slice(before)), /"value","43"/, 'stepUp must trigger sync');

    before = messages.length;
    numberInput!.stepDown(3);
    await new Promise((resolve) => setTimeout(resolve, 10));
    assert.match(JSON.stringify(messages.slice(before)), /"value","40"/, 'stepDown must trigger sync');

    before = messages.length;
    dateInput!.valueAsDate = new Date(Date.UTC(2026, 4, 15));
    await new Promise((resolve) => setTimeout(resolve, 10));
    assert.match(JSON.stringify(messages.slice(before)), /"value","2026-05-15"/, 'valueAsDate must trigger sync');

    before = messages.length;
    textInput!.setRangeText('catty', 6, 11);
    textarea!.setRangeText('gamma', 6, 10);
    await new Promise((resolve) => setTimeout(resolve, 10));
    const rangePayload = JSON.stringify(messages.slice(before));
    assert.match(rangePayload, /"value","hello catty"/, 'input.setRangeText must trigger sync');
    assert.match(rangePayload, /"value","alpha gamma"/, 'textarea.setRangeText must trigger sync');

    receive({ kind: 'host-ui.close', instanceId: 'mut-1' });
    assert.equal(Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'valueAsNumber')?.set, origValueAsNumber?.set);
    assert.equal(Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'valueAsDate')?.set, origValueAsDate?.set);
    assert.equal(Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'stepUp')?.value, origStepUp?.value);
    assert.equal(Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'stepDown')?.value, origStepDown?.value);
    assert.equal(Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'setRangeText')?.value, origInputSetRangeText?.value);
    assert.equal(Object.getOwnPropertyDescriptor(dom.window.HTMLTextAreaElement.prototype, 'setRangeText')?.value, origTextareaSetRangeText?.value);
  } finally {
    registration.dispose();
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    dom.window.close();
  }
});

test('hostReact widgets and extended surface events round-trip cleanly through hostDom', async () => {
  const dom = new JSDOM('<!doctype html><body></body>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLSelectElement', 'HTMLOptionElement', 'HTMLFormElement', 'Node', 'MutationObserver', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });

  const { act } = await import('react');
  const { remoteId } = await import('@remote-dom/core/elements');
  const {
    registerHostReactView,
    usePluginShortcuts,
    PluginPopover,
    PluginCodeEditor,
    PluginDataGrid,
    PluginSplitPane,
    PluginErCanvas,
  } = await import('./hostReact.js');

  let receive: (value: JsonValue) => void = () => {};
  const messages: Array<Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>> = [];
  const views = {
    onDidReceiveMessage(_id: string, listener: (value: JsonValue) => void) { receive = listener; return { dispose() {} }; },
    postMessage(_id: string, value: JsonValue) { messages.push(value as unknown as Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>); },
    getState: async () => undefined,
    setState: async () => {},
  };

  const received: Record<string, unknown> = {};
  const globalShortcuts: string[] = [];
  function IdeView() {
    usePluginShortcuts((sc) => { globalShortcuts.push(sc); });
    return (
      <div data-plugin-chrome="full-bleed">
        <button
          id="row-btn"
          onDoubleClick={(e) => { received.dblclick = { x: e.clientX, y: e.clientY }; }}
          onContextMenu={(e) => { received.contextmenu = { x: e.clientX, y: e.clientY }; }}
        >
          Row
        </button>
        <PluginPopover anchorX={40} anchorY={60} width={240} maxHeight={300} open onClose={() => { received.dismissed = true; }}>
          <span>Action</span>
        </PluginPopover>
        <PluginSplitPane direction="horizontal" initialSize={260} onResizeEnd={(d) => { received.resizeEnd = d; }}>
          <PluginCodeEditor value="SELECT 1;" language="sql" onExecute={(d) => { received.execute = d; }} onShortcut={(d) => { received.editorShortcut = d; }} />
          <PluginDataGrid
            columns={[{ name: 'id', primaryKey: true, foreignKey: { table: 'users', column: 'id' } }]}
            hiddenColumns={[]}
            rows={[{ id: 1 }]}
            editable
            onCellEdit={(d) => { received.cellEdit = d; }}
            onFkJump={(d) => { received.fkJump = d; }}
            onCellCopy={(d) => { received.cellCopy = d; }}
            onCellDoubleClick={(d) => { received.cellDoubleClick = d; }}
          />
        </PluginSplitPane>
        <PluginErCanvas
          tables={[{ name: 'users', columns: [{ name: 'id', type: 'int', isPk: true }] }]}
          relations={[]}
          onTableClick={(d) => { received.tableClick = d; }}
          onTableDoubleClick={(d) => { received.tableDoubleClick = d; }}
          onExportSvg={(d) => { received.exportSvg = d; }}
        />
      </div>
    );
  }

  const registration = registerHostReactView(views, 'com.example.ide', () => <IdeView />);
  try {
    await act(async () => {
      receive({ kind: 'host-ui.open', instanceId: 'ide-1' });
      await new Promise((resolve) => setTimeout(resolve, 20));
    });

    const btn = document.getElementById('row-btn')!;
    const editorEl = document.querySelector('[data-plugin-widget="code-editor"]')!;
    const gridEl = document.querySelector('[data-plugin-widget="data-grid"]')!;
    const splitEl = document.querySelector('[data-plugin-widget="split-pane"]')!;
    const erEl = document.querySelector('[data-plugin-widget="er-canvas"]')!;
    const popoverEl = document.querySelector('[data-plugin-popover="true"]')!;

    assert.equal(popoverEl.getAttribute('data-plugin-anchor-x'), '40');
    assert.equal(popoverEl.getAttribute('data-plugin-anchor-y'), '60');
    assert.equal(popoverEl.getAttribute('data-plugin-popover-width'), '240');
    assert.equal(popoverEl.getAttribute('data-plugin-popover-max-height'), '300');

    await act(async () => {
      receive({ kind: 'host-ui.event', instanceId: 'ide-1', event: { type: 'dblclick', nodeId: remoteId(btn), x: 12, y: 34 } });
      receive({ kind: 'host-ui.event', instanceId: 'ide-1', event: { type: 'contextmenu', nodeId: remoteId(btn), x: 56, y: 78 } });
      receive({ kind: 'host-ui.event', instanceId: 'ide-1', event: { type: 'keydown', nodeId: remoteId(btn), key: 'k', metaKey: true } });
      receive({ kind: 'host-ui.event', instanceId: 'ide-1', event: { type: 'widget', nodeId: remoteId(editorEl), widgetEvent: 'execute', detail: { value: 'SELECT 1;', selectedText: '', currentStatement: 'SELECT 1' } } });
      receive({ kind: 'host-ui.event', instanceId: 'ide-1', event: { type: 'widget', nodeId: remoteId(editorEl), widgetEvent: 'shortcut', detail: { shortcut: 'mod+s' } } });
      receive({ kind: 'host-ui.event', instanceId: 'ide-1', event: { type: 'widget', nodeId: remoteId(gridEl), widgetEvent: 'shortcut', detail: { shortcut: 'mod+z' } } });
      receive({ kind: 'host-ui.event', instanceId: 'ide-1', event: { type: 'widget', nodeId: remoteId(gridEl), widgetEvent: 'cellEdit', detail: { rowIndex: 0, colName: 'id', value: '2', isNull: false } } });
      receive({ kind: 'host-ui.event', instanceId: 'ide-1', event: { type: 'widget', nodeId: remoteId(gridEl), widgetEvent: 'fkJump', detail: { rowIndex: 0, colName: 'id', value: 1, targetTable: 'users', targetColumn: 'id' } } });
      receive({ kind: 'host-ui.event', instanceId: 'ide-1', event: { type: 'widget', nodeId: remoteId(gridEl), widgetEvent: 'cellCopy', detail: { text: '1', rowIndex: 0, colName: 'id', rowIndices: [0] } } });
      receive({ kind: 'host-ui.event', instanceId: 'ide-1', event: { type: 'widget', nodeId: remoteId(gridEl), widgetEvent: 'cellDoubleClick', detail: { rowIndex: 0, colName: 'id', value: 1 } } });
      receive({ kind: 'host-ui.event', instanceId: 'ide-1', event: { type: 'widget', nodeId: remoteId(splitEl), widgetEvent: 'resizeEnd', detail: { size: 320, collapsed: false } } });
      receive({ kind: 'host-ui.event', instanceId: 'ide-1', event: { type: 'widget', nodeId: remoteId(erEl), widgetEvent: 'tableClick', detail: { table: 'users' } } });
      receive({ kind: 'host-ui.event', instanceId: 'ide-1', event: { type: 'widget', nodeId: remoteId(erEl), widgetEvent: 'tableDoubleClick', detail: { table: 'users' } } });
      receive({ kind: 'host-ui.event', instanceId: 'ide-1', event: { type: 'widget', nodeId: remoteId(erEl), widgetEvent: 'exportSvg', detail: { svg: '<svg/>' } } });
    });

    assert.deepEqual(received.dblclick, { x: 12, y: 34 });
    assert.deepEqual(received.contextmenu, { x: 56, y: 78 });
    assert.deepEqual(received.execute, { value: 'SELECT 1;', selectedText: '', currentStatement: 'SELECT 1' });
    assert.deepEqual(received.editorShortcut, { shortcut: 'mod+s' });
    // editorEl consumed mod+s via onShortcut (must NOT double-fire usePluginShortcuts);
    // btn (Shadow DOM) and gridEl (no onShortcut) bubble to usePluginShortcuts once each.
    assert.deepEqual(globalShortcuts, ['mod+k', 'mod+z']);
    assert.deepEqual(received.cellEdit, { rowIndex: 0, colName: 'id', value: '2', isNull: false });
    assert.deepEqual(received.fkJump, { rowIndex: 0, colName: 'id', value: 1, targetTable: 'users', targetColumn: 'id' });
    assert.deepEqual(received.cellCopy, { text: '1', rowIndex: 0, colName: 'id', rowIndices: [0] });
    assert.deepEqual(received.cellDoubleClick, { rowIndex: 0, colName: 'id', value: 1 });
    assert.deepEqual(received.resizeEnd, { size: 320, collapsed: false });
    assert.deepEqual(received.tableClick, { table: 'users' });
    assert.deepEqual(received.tableDoubleClick, { table: 'users' });
    assert.deepEqual(received.exportSvg, { svg: '<svg/>' });
    await act(async () => { receive({ kind: 'host-ui.close', instanceId: 'ide-1' }); });
  } finally {
    await act(async () => { registration.dispose(); });
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
    dom.window.close();
  }
});

test('PluginBiChart serializes props and forwards datumClick, exportSvg, exportPng, and shortcut events', async () => {
  const dom = new JSDOM('<!doctype html><body></body>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLSelectElement', 'HTMLOptionElement', 'HTMLFormElement', 'Node', 'MutationObserver', 'Event', 'MouseEvent', 'CustomEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });
  const { default: React, act } = await import('react');
  const { remoteId } = await import('@remote-dom/core/elements');
  const { registerHostReactView, PluginBiChart } = await import('./hostReact.js');

  let receive: (value: JsonValue) => void = () => {};
  const views = {
    onDidReceiveMessage(_id: string, listener: (value: JsonValue) => void) { receive = listener; return { dispose() {} }; },
    postMessage() {},
    getState: async () => undefined,
    setState: async () => {},
  };

  const received: Record<string, unknown> = {};
  const registration = registerHostReactView(views, 'com.example.bi', () => (
    React.createElement(PluginBiChart, {
      type: 'combo',
      title: 'Revenue vs Orders',
      categories: ['Jan', 'Feb'],
      series: [{ id: 'rev', name: 'Revenue', data: [100, 200], renderAs: 'bar' }],
      onDatumClick: (detail) => { received.datumClick = detail; },
      onExportSvg: (detail) => { received.exportSvg = detail; },
      onExportPng: (detail) => { received.exportPng = detail; },
      onShortcut: (detail) => { received.shortcut = detail; },
    })
  ));

  try {
    await act(async () => { receive({ kind: 'host-ui.open', instanceId: 'bi-1' }); await new Promise((r) => setTimeout(r, 20)); });
    const biEl = document.querySelector<HTMLElement>('[data-plugin-widget="bi-chart"]')!;
    assert.ok(biEl, 'PluginBiChart must emit data-plugin-widget="bi-chart"');
    const parsed = JSON.parse(biEl.getAttribute('data-plugin-widget-props') || '{}');
    assert.equal(parsed.type, 'combo');
    assert.equal(parsed.title, 'Revenue vs Orders');

    await act(async () => {
      receive({ kind: 'host-ui.event', instanceId: 'bi-1', event: { type: 'widget', nodeId: remoteId(biEl), widgetEvent: 'datumClick', detail: { seriesIndex: 0, seriesName: 'Revenue', datumIndex: 1, category: 'Feb', value: 200 } } });
      receive({ kind: 'host-ui.event', instanceId: 'bi-1', event: { type: 'widget', nodeId: remoteId(biEl), widgetEvent: 'exportSvg', detail: { svg: '<svg/>', suggestedName: 'revenue.svg' } } });
      receive({ kind: 'host-ui.event', instanceId: 'bi-1', event: { type: 'widget', nodeId: remoteId(biEl), widgetEvent: 'exportPng', detail: { suggestedName: 'revenue.png', downloadedByHost: true } } });
      receive({ kind: 'host-ui.event', instanceId: 'bi-1', event: { type: 'widget', nodeId: remoteId(biEl), widgetEvent: 'shortcut', detail: { shortcut: 'mod+k' } } });
    });

    assert.deepEqual(received.datumClick, { seriesIndex: 0, seriesName: 'Revenue', datumIndex: 1, category: 'Feb', value: 200 });
    assert.deepEqual(received.exportSvg, { svg: '<svg/>', suggestedName: 'revenue.svg' });
    assert.deepEqual(received.exportPng, { suggestedName: 'revenue.png', downloadedByHost: true });
    assert.deepEqual(received.shortcut, { shortcut: 'mod+k' });
    await act(async () => { receive({ kind: 'host-ui.close', instanceId: 'bi-1' }); });
  } finally {
    await act(async () => { registration.dispose(); });
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
    dom.window.close();
  }
});

test('registerHostReactView still completes initial loading for components that render null', async () => {
  const dom = new JSDOM('<!doctype html><body></body>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLSelectElement', 'HTMLFormElement', 'Node', 'MutationObserver', 'Event', 'MouseEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });
  const { act } = await import('react');
  const { registerHostReactView } = await import('./hostReact.js');
  let receive: (value: JsonValue) => void = () => {};
  const messages: Array<Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>> = [];
  const views = {
    onDidReceiveMessage(_id: string, listener: (value: JsonValue) => void) { receive = listener; return { dispose() {} }; },
    postMessage(_id: string, value: JsonValue) { messages.push(value as unknown as Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>); },
    getState: async () => undefined,
    setState: async () => {},
  };
  const registration = registerHostReactView(views, 'com.example.empty', () => null, '.x{display:block}');
  try {
    await act(async () => { receive({ kind: 'host-ui.open', instanceId: 'empty-1' }); await new Promise((resolve) => setTimeout(resolve, 20)); });
    assert.ok(messages.length >= 1, 'empty component must still publish an initial update');
    assert.equal(messages[0].sequence, 1);
    assert.equal(messages[0].css, '.x{display:block}');
    await act(async () => { receive({ kind: 'host-ui.close', instanceId: 'empty-1' }); });
  } finally {
    await act(async () => { registration.dispose(); });
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
    dom.window.close();
  }
});

test('hostDom dispatches pointer drag, pan, cancel, and wheel zoom events into a React graph fixture', async () => {
  const dom = new JSDOM('<!doctype html><body></body>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLSelectElement', 'HTMLOptionElement', 'HTMLFormElement', 'Node', 'MutationObserver', 'Event', 'MouseEvent', 'WheelEvent', 'CustomEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });

  const { act, useEffect, useRef, useState } = await import('react');
  const { remoteId } = await import('@remote-dom/core/elements');
  const { registerHostReactView } = await import('./hostReact.js');

  let receive: (value: JsonValue) => void = () => {};
  const messages: Array<Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>> = [];
  const views = {
    onDidReceiveMessage(_id: string, listener: (value: JsonValue) => void) { receive = listener; return { dispose() {} }; },
    postMessage(_id: string, value: JsonValue) { messages.push(value as unknown as Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>); },
    getState: async () => undefined,
    setState: async () => {},
    setBadge: async () => {},
  };

  const log: Array<Record<string, unknown>> = [];

  function GraphFixture() {
    const stageRef = useRef<HTMLDivElement | null>(null);
    const [nodeA, setNodeA] = useState({ x: 100, y: 100 });
    const nodeB = { x: 300, y: 100 };
    const [viewport, setViewport] = useState({ x: 0, y: 0, zoom: 1 });
    const [showHandle, setShowHandle] = useState(true);
    const dragRef = useRef<
      | { kind: 'node'; pointerId: number; startX: number; startY: number; originX: number; originY: number }
      | { kind: 'pan'; pointerId: number; startX: number; startY: number; originX: number; originY: number }
      | null
    >(null);

    useEffect(() => {
      const el = stageRef.current;
      if (!el) return;
      const onWheel = (event: WheelEvent) => {
        event.preventDefault();
        log.push({
          type: 'wheel',
          clientX: event.clientX,
          clientY: event.clientY,
          deltaX: event.deltaX,
          deltaY: event.deltaY,
          deltaMode: event.deltaMode,
          ctrlKey: event.ctrlKey,
        });
        setViewport((prev) => ({
          ...prev,
          zoom: Math.round(prev.zoom * (event.deltaY < 0 ? 1.25 : 0.8) * 100) / 100,
        }));
      };
      el.addEventListener('wheel', onWheel, { passive: false });
      return () => el.removeEventListener('wheel', onWheel);
    }, []);

    const dx = nodeB.x - nodeA.x;
    const dy = nodeB.y - nodeA.y;
    const edgeLength = Math.round(Math.hypot(dx, dy));
    const edgeAngle = Math.round((Math.atan2(dy, dx) * 180) / Math.PI);

    return (
      <div
        id="graph-stage"
        ref={stageRef}
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          log.push({ type: 'stage-down', pointerId: e.pointerId, clientX: e.clientX, clientY: e.clientY, buttons: e.buttons });
          dragRef.current = { kind: 'pan', pointerId: e.pointerId, startX: e.clientX, startY: e.clientY, originX: viewport.x, originY: viewport.y };
        }}
        onPointerMove={(e) => {
          const drag = dragRef.current;
          if (!drag || drag.pointerId !== e.pointerId) return;
          log.push({ type: 'move', pointerId: e.pointerId, clientX: e.clientX, clientY: e.clientY, shiftKey: e.shiftKey });
          if (drag.kind === 'node') {
            setNodeA({ x: drag.originX + (e.clientX - drag.startX), y: drag.originY + (e.clientY - drag.startY) });
          } else {
            setViewport((prev) => ({ ...prev, x: drag.originX + (e.clientX - drag.startX), y: drag.originY + (e.clientY - drag.startY) }));
          }
        }}
        onPointerUp={(e) => {
          if (dragRef.current?.pointerId === e.pointerId) {
            log.push({ type: 'up', pointerId: e.pointerId, clientX: e.clientX, clientY: e.clientY });
            dragRef.current = null;
          }
        }}
        onPointerCancel={(e) => {
          if (dragRef.current?.pointerId === e.pointerId) {
            log.push({ type: 'cancel', pointerId: e.pointerId });
            dragRef.current = null;
          }
        }}
      >
        <div id="graph-world" style={{ transform: `translate(${viewport.x}px, ${viewport.y}px) scale(${viewport.zoom})` }}>
          <div
            id="edge-ab"
            style={{ width: `${edgeLength}px`, transform: `translate(${nodeA.x}px, ${nodeA.y}px) rotate(${edgeAngle}deg)` }}
          />
          <button
            id="node-a"
            type="button"
            style={{ transform: `translate(${nodeA.x}px, ${nodeA.y}px)` }}
            onPointerDown={(e) => {
              if (e.button !== 0) return;
              e.stopPropagation();
              log.push({ type: 'node-down', pointerId: e.pointerId, clientX: e.clientX, clientY: e.clientY, button: e.button, buttons: e.buttons });
              dragRef.current = { kind: 'node', pointerId: e.pointerId, startX: e.clientX, startY: e.clientY, originX: nodeA.x, originY: nodeA.y };
            }}
          >
            Node A
          </button>
          {showHandle && (
            <button
              id="ephemeral-handle"
              type="button"
              onPointerDown={(e) => {
                e.stopPropagation();
                dragRef.current = { kind: 'node', pointerId: e.pointerId, startX: e.clientX, startY: e.clientY, originX: nodeA.x, originY: nodeA.y };
                setShowHandle(false);
              }}
            >
              Handle
            </button>
          )}
        </div>
      </div>
    );
  }

  const registration = registerHostReactView(views, 'com.example.graph', () => <GraphFixture />);
  try {
    await act(async () => {
      receive({ kind: 'host-ui.open', instanceId: 'graph-1' });
      await new Promise((resolve) => setTimeout(resolve, 20));
    });

    const stage = document.getElementById('graph-stage')!;
    const world = document.getElementById('graph-world')!;
    const edge = document.getElementById('edge-ab')!;
    const nodeAEl = document.getElementById('node-a')!;
    const ephemeralHandle = document.getElementById('ephemeral-handle')!;
    assert.equal(nodeAEl.style.transform, 'translate(100px, 100px)');
    assert.equal(edge.style.width, '200px');

    // 1. Node drag: node moves by (+60, +80) and incident edge recomputes length and start transform
    const nodeAId = remoteId(nodeAEl);
    await act(async () => {
      receive({ kind: 'host-ui.event', instanceId: 'graph-1', event: { eventId: 1, type: 'pointerdown', nodeId: nodeAId, x: 100, y: 100, pointerId: 4, button: 0, buttons: 1, pointerType: 'mouse' } });
      receive({ kind: 'host-ui.event', instanceId: 'graph-1', event: { eventId: 2, type: 'pointermove', nodeId: nodeAId, x: 160, y: 180, pointerId: 4, button: -1, buttons: 1, shiftKey: true } });
      receive({ kind: 'host-ui.event', instanceId: 'graph-1', event: { eventId: 3, type: 'pointerup', nodeId: nodeAId, x: 160, y: 180, pointerId: 4, button: 0, buttons: 0 } });
      // Subsequent move after pointerup must not drag the node further
      receive({ kind: 'host-ui.event', instanceId: 'graph-1', event: { eventId: 4, type: 'pointermove', nodeId: nodeAId, x: 260, y: 260, pointerId: 4, button: -1, buttons: 0 } });
      await new Promise((resolve) => setTimeout(resolve, 20));
    });

    assert.equal(nodeAEl.style.transform, 'translate(160px, 180px)', 'node transform must move by pointer delta');
    const expectedLen = Math.round(Math.hypot(300 - 160, 100 - 180));
    const expectedAngle = Math.round((Math.atan2(100 - 180, 300 - 160) * 180) / Math.PI);
    assert.equal(edge.style.width, `${expectedLen}px`, 'incident edge length must follow dragged node');
    assert.equal(edge.style.transform, `translate(160px, 180px) rotate(${expectedAngle}deg)`, 'incident edge origin/angle must follow dragged node');
    assert.deepEqual(log.slice(0, 3), [
      { type: 'node-down', pointerId: 4, clientX: 100, clientY: 100, button: 0, buttons: 1 },
      { type: 'move', pointerId: 4, clientX: 160, clientY: 180, shiftKey: true },
      { type: 'up', pointerId: 4, clientX: 160, clientY: 180 },
    ]);
    assert.equal(messages.at(-1)?.acknowledgedEvent, 4);

    // 2. Stage pan + pointercancel + wheel zoom
    const stageId = remoteId(stage);
    await act(async () => {
      receive({ kind: 'host-ui.event', instanceId: 'graph-1', event: { eventId: 5, type: 'pointerdown', nodeId: stageId, x: 200, y: 200, pointerId: 5, button: 0, buttons: 1 } });
      receive({ kind: 'host-ui.event', instanceId: 'graph-1', event: { eventId: 6, type: 'pointermove', nodeId: stageId, x: 245, y: 175, pointerId: 5, button: -1, buttons: 1 } });
      receive({ kind: 'host-ui.event', instanceId: 'graph-1', event: { eventId: 7, type: 'pointercancel', nodeId: stageId, x: 245, y: 175, pointerId: 5, button: -1, buttons: 0 } });
      receive({ kind: 'host-ui.event', instanceId: 'graph-1', event: { eventId: 8, type: 'wheel', nodeId: stageId, x: 210, y: 140, deltaX: 5, deltaY: -120, deltaMode: 0, ctrlKey: true } });
      await new Promise((resolve) => setTimeout(resolve, 20));
    });

    assert.equal(world.style.transform, 'translate(45px, -25px) scale(1.25)', 'stage pan and wheel zoom must update viewport transform');
    assert.deepEqual(log.at(-1), {
      type: 'wheel',
      clientX: 210,
      clientY: 140,
      deltaX: 5,
      deltaY: -120,
      deltaMode: 0,
      ctrlKey: true,
    });
    assert.equal(log.some((entry) => entry.type === 'cancel' && entry.pointerId === 5), true);

    // 3. Unmounting the originating pointerdown node mid-gesture still delivers pointermove/pointerup to surviving ancestors
    const handleId = remoteId(ephemeralHandle);
    await act(async () => {
      receive({ kind: 'host-ui.event', instanceId: 'graph-1', event: { eventId: 9, type: 'pointerdown', nodeId: handleId, x: 10, y: 10, pointerId: 6, button: 0, buttons: 1 } });
    });
    assert.equal(document.getElementById('ephemeral-handle'), null, 'ephemeral handle unmounted on pointerdown');
    await act(async () => {
      receive({ kind: 'host-ui.event', instanceId: 'graph-1', event: { eventId: 10, type: 'pointermove', nodeId: handleId, x: 35, y: 20, pointerId: 6, button: -1, buttons: 1 } });
      receive({ kind: 'host-ui.event', instanceId: 'graph-1', event: { eventId: 11, type: 'pointerup', nodeId: handleId, x: 35, y: 20, pointerId: 6, button: 0, buttons: 0 } });
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    assert.equal(nodeAEl.style.transform, 'translate(185px, 190px)', 'pointermove after target unmount must still bubble to surviving stage');
    assert.equal(log.some((entry) => entry.type === 'up' && entry.pointerId === 6), true, 'pointerup after target unmount must terminate drag cleanly');

    await act(async () => { receive({ kind: 'host-ui.close', instanceId: 'graph-1' }); });
  } finally {
    await act(async () => { registration.dispose(); });
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
    dom.window.close();
  }
});

test('registerHostReactView ignores host-ui.activate without remounting or dropping the mounted view', async () => {
  const dom = new JSDOM('<!doctype html><body></body>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLSelectElement', 'HTMLFormElement', 'Node', 'MutationObserver', 'Event', 'MouseEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });
  const { act, useEffect, useState } = await import('react');
  const { registerHostReactView } = await import('./hostReact.js');

  const listeners = new Set<(value: JsonValue) => void>();
  const messages: Array<Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>> = [];
  const views = {
    onDidReceiveMessage(_id: string, listener: (value: JsonValue) => void) {
      listeners.add(listener);
      return { dispose() { listeners.delete(listener); } };
    },
    postMessage(_id: string, value: JsonValue) {
      messages.push(value as unknown as Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>);
    },
    getState: async () => undefined,
    setState: async () => {},
    setBadge: async () => {},
    open: async () => ({ opened: true, focused: true }),
  };
  const deliver = (value: JsonValue) => { for (const listener of listeners) listener(value); };

  let mountCount = 0;
  let unmountCount = 0;
  const activatedPayloads: JsonValue[] = [];
  const pluginListener = views.onDidReceiveMessage('com.example.workbench', (msg) => {
    if (msg && typeof msg === 'object' && !Array.isArray(msg) && msg.kind === 'host-ui.activate') {
      activatedPayloads.push(msg);
    }
  });

  function Workbench() {
    const [count] = useState(() => ++mountCount);
    useEffect(() => () => { unmountCount += 1; }, []);
    return <div id="workbench-root">Mount #{count}</div>;
  }

  const registration = registerHostReactView(views, 'com.example.workbench', () => <Workbench />);
  try {
    await act(async () => {
      deliver({ kind: 'host-ui.open', instanceId: 'wb-1' });
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    assert.equal(mountCount, 1);
    assert.equal(unmountCount, 0);
    assert.equal(document.querySelectorAll('#workbench-root').length, 1);
    assert.equal(document.getElementById('workbench-root')?.textContent, 'Mount #1');

    // Sending host-ui.activate must neither remount nor drop the existing view.
    await act(async () => {
      deliver({ kind: 'host-ui.activate', instanceId: 'wb-1', params: { connectionId: 'db-42' } });
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    assert.equal(mountCount, 1, 'host-ui.activate must not remount the view');
    assert.equal(unmountCount, 0, 'host-ui.activate must not unmount the view');
    assert.equal(document.querySelectorAll('#workbench-root').length, 1, 'host-ui.activate must not create a second instance');
    assert.deepEqual(activatedPayloads, [{ kind: 'host-ui.activate', instanceId: 'wb-1', params: { connectionId: 'db-42' } }]);

    await act(async () => { deliver({ kind: 'host-ui.close', instanceId: 'wb-1' }); });
    assert.equal(unmountCount, 1);
  } finally {
    pluginListener.dispose();
    await act(async () => { registration.dispose(); });
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
    dom.window.close();
  }
});

test('registerHostReactView keeps host remote tree valid when keyed siblings reorder in a single commit', async () => {
  const dom = new JSDOM('<!doctype html><body></body>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLSelectElement', 'HTMLOptionElement', 'HTMLFormElement', 'Node', 'MutationObserver', 'Event', 'MouseEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });

  const { act, useState } = await import('react');
  const { registerHostReactView } = await import('./hostReact.js');
  const { createPluginRemoteTree } = await import('../../../application/state/pluginRemoteTree.js');

  const staged = createPluginRemoteTree();
  let latestTree = staged.snapshot();
  let receive: (value: JsonValue) => void = () => {};
  const views = {
    onDidReceiveMessage(_id: string, listener: (value: JsonValue) => void) { receive = listener; return { dispose() {} }; },
    postMessage(_id: string, value: JsonValue) {
      const msg = value as unknown as Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>;
      if (msg.kind === 'host-ui.update') {
        latestTree = staged.apply(msg.mutations);
      }
    },
    getState: async () => undefined,
    setState: async () => {},
  };

  let setOrder!: (next: string[]) => void;
  let setSplit!: (moved: boolean) => void;
  function ReorderableList() {
    const [order, updateOrder] = useState(['1', '3', '2']);
    const [moved, updateMoved] = useState(false);
    setOrder = updateOrder;
    setSplit = updateMoved;
    return (
      <div>
        <div id="menu-list">
          {order.map((label) => (
            <button key={label} type="button">
              <span>{label}</span>
            </button>
          ))}
        </div>
        <div id="box-a">{!moved ? <span key="x" id="mover">moved</span> : null}</div>
        <div id="box-b">{moved ? <span key="x" id="mover">moved</span> : null}</div>
      </div>
    );
  }

  const registration = registerHostReactView(views, 'com.example.reorder', () => <ReorderableList />);
  const collectTexts = (node: unknown): string[] => {
    if (!node || typeof node !== 'object') return [];
    const n = node as { type?: number; data?: string; children?: unknown[] };
    if (n.type === 3) return [n.data ?? ''];
    return (n.children ?? []).flatMap(collectTexts);
  };
  const findMenuTexts = () => {
    const root = JSON.stringify(latestTree);
    const match = root.match(/"id":"[^"]*","type":1,"element":"div","attributes":\{"id":"menu-list"\}[^]*/);
    assert.ok(match, 'menu-list must exist');
    const walk = (n: unknown): unknown => {
      if (!n || typeof n !== 'object') return null;
      const el = n as { element?: string; attributes?: Record<string, string>; children?: unknown[] };
      if (el.element === 'div' && el.attributes?.id === 'menu-list') return el;
      for (const c of el.children ?? []) {
        const hit = walk(c);
        if (hit) return hit;
      }
      return null;
    };
    return collectTexts(walk(latestTree));
  };

  try {
    await act(async () => {
      receive({ kind: 'host-ui.open', instanceId: 'reorder-1' });
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    assert.deepEqual(findMenuTexts(), ['1', '3', '2']);

    // Reverse / reorder 3 keyed siblings in a single React commit (exact Issue #6 Distinct list scenario)
    await act(async () => {
      setOrder(['2', '3', '1']);
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    assert.deepEqual(findMenuTexts(), ['2', '3', '1']);

    await act(async () => {
      setOrder(['3', '1', '2']);
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    assert.deepEqual(findMenuTexts(), ['3', '1', '2']);

    // Cross-parent reparenting + sibling reorder in the same commit
    await act(async () => {
      setOrder(['1', '2', '3']);
      setSplit(true);
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    assert.deepEqual(findMenuTexts(), ['1', '2', '3']);
    assert.equal(staged.isFailed(), false);

    await act(async () => { receive({ kind: 'host-ui.close', instanceId: 'reorder-1' }); });
  } finally {
    await act(async () => { registration.dispose(); });
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
    dom.window.close();
  }
});

test('hostDom reconciles physical DOM moves across parents, newly created wrappers, and 5-child permutations cleanly', async () => {
  const dom = new JSDOM('<!doctype html><body></body>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLSelectElement', 'HTMLOptionElement', 'HTMLFormElement', 'Node', 'MutationObserver', 'Event', 'MouseEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }

  const { registerHostDomView } = await import('./hostDom.js');
  const { createPluginRemoteTree } = await import('../../../application/state/pluginRemoteTree.js');
  const staged = createPluginRemoteTree();
  let latestTree = staged.snapshot();
  let receive: (value: JsonValue) => void = () => {};
  const views = {
    onDidReceiveMessage(_id: string, listener: (value: JsonValue) => void) { receive = listener; return { dispose() {} }; },
    postMessage(_id: string, value: JsonValue) {
      const msg = value as unknown as Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>;
      if (msg.kind === 'host-ui.update') latestTree = staged.apply(msg.mutations);
    },
    getState: async () => undefined,
    setState: async () => {},
  };

  let boxA!: HTMLDivElement;
  let boxB!: HTMLDivElement;
  let list!: HTMLDivElement;
  let items: HTMLSpanElement[] = [];
  const registration = registerHostDomView(views, 'com.example.dommove', (container) => {
    boxA = document.createElement('div');
    boxA.id = 'box-a';
    boxB = document.createElement('div');
    boxB.id = 'box-b';
    list = document.createElement('div');
    list.id = 'list';
    items = ['a', 'b', 'c', 'd', 'e'].map((label) => {
      const span = document.createElement('span');
      span.setAttribute('data-k', label);
      span.textContent = label;
      list.appendChild(span);
      return span;
    });
    const mover = document.createElement('p');
    mover.id = 'mover';
    mover.setAttribute('title', 'before');
    mover.textContent = 'initial';
    boxA.appendChild(mover);
    container.append(boxA, boxB, list);
  });

  const textsInside = (id: string): string[] => {
    const walk = (n: unknown): unknown => {
      if (!n || typeof n !== 'object') return null;
      const el = n as { attributes?: Record<string, string>; children?: unknown[] };
      if (el.attributes?.id === id) return el;
      for (const c of el.children ?? []) {
        const hit = walk(c);
        if (hit) return hit;
      }
      return null;
    };
    const collect = (n: unknown): string[] => {
      if (!n || typeof n !== 'object') return [];
      const x = n as { type?: number; data?: string; children?: unknown[] };
      return x.type === 3 ? [x.data ?? ''] : (x.children ?? []).flatMap(collect);
    };
    return collect(walk(latestTree));
  };

  try {
    receive({ kind: 'host-ui.open', instanceId: 'dom-move-1' });
    await new Promise((resolve) => setTimeout(resolve, 20));
    assert.deepEqual(textsInside('list'), ['a', 'b', 'c', 'd', 'e']);
    assert.deepEqual(textsInside('box-a'), ['initial']);

    // Mutate attributes & text, move #mover into a newly created wrapper inside #box-b,
    // and shuffle #list + insert a new element in one synchronous task.
    const mover = boxA.querySelector('#mover')!;
    mover.removeAttribute('title');
    mover.setAttribute('data-state', 'moved');
    mover.firstChild!.nodeValue = 'after';
    const wrapper = document.createElement('section');
    wrapper.appendChild(mover);
    boxB.appendChild(wrapper);

    const extra = document.createElement('span');
    extra.textContent = 'f';
    list.replaceChildren(items[4]!, extra, items[1]!, items[3]!, items[0]!);

    await new Promise((resolve) => setTimeout(resolve, 20));
    assert.equal(staged.isFailed(), false);
    assert.deepEqual(textsInside('box-a'), []);
    assert.deepEqual(textsInside('box-b'), ['after']);
    assert.deepEqual(textsInside('list'), ['e', 'f', 'b', 'd', 'a']);
  } finally {
    registration.dispose();
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    dom.window.close();
  }
});

test('hostDom preserves leading header and nav siblings across React Suspense lazy tab switches', async () => {
  const dom = new JSDOM('<!doctype html><body></body>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLSelectElement', 'HTMLOptionElement', 'HTMLFormElement', 'Node', 'MutationObserver', 'Event', 'MouseEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });

  const React = await import('react');
  const { act } = React;
  const { registerHostReactView } = await import('./hostReact.js');
  const { createPluginRemoteTree } = await import('../../../application/state/pluginRemoteTree.js');
  const staged = createPluginRemoteTree();
  let latestTree = staged.snapshot();
  let receive: (value: JsonValue) => void = () => {};
  const views = {
    onDidReceiveMessage(_id: string, listener: (value: JsonValue) => void) { receive = listener; return { dispose() {} }; },
    postMessage(_id: string, value: JsonValue) {
      const msg = value as unknown as Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>;
      if (msg.kind === 'host-ui.update') latestTree = staged.apply(msg.mutations);
    },
    getState: async () => undefined,
    setState: async () => {},
  };

  const makeLazyTab = (name: string) => React.lazy(
    () => new Promise<{ default: React.ComponentType }>((resolve) => {
      setTimeout(() => {
        resolve({
          default: () => React.createElement('div', { className: 'nm-content', 'data-tab': name }, `Tab ${name}`),
        });
      }, 15);
    }),
  );
  const HealthTab = makeLazyTab('health');
  const ProcessTab = makeLazyTab('processes');
  const ServiceTab = makeLazyTab('services');

  function HostWorkbenchFixture() {
    const [tab, setTab] = React.useState<'overview' | 'health' | 'processes' | 'services'>('overview');
    return React.createElement(
      'div',
      { className: 'nm-main' },
      React.createElement(
        'header',
        { className: 'nm-topbar' },
        React.createElement('h2', null, 'Host Header'),
        tab === 'overview' && React.createElement('button', { type: 'button', id: 'overview-only-btn' }, 'Customize'),
      ),
      React.createElement(
        'nav',
        { className: 'nm-tabs', role: 'tablist' },
        (['overview', 'health', 'processes', 'services'] as const).map((key) =>
          React.createElement(
            'button',
            { key, type: 'button', role: 'tab', 'data-tab-btn': key, onClick: () => setTab(key) },
            key,
          ),
        ),
      ),
      tab === 'overview'
        ? React.createElement('div', { className: 'nm-content', 'data-tab': 'overview' }, 'Tab overview')
        : React.createElement(
            React.Suspense,
            { fallback: React.createElement('div', { className: 'nm-content' }, 'Loading...') },
            tab === 'health' && React.createElement(HealthTab),
            tab === 'processes' && React.createElement(ProcessTab),
            tab === 'services' && React.createElement(ServiceTab),
          ),
    );
  }

  const findByAttr = (node: unknown, attr: string, expected: string): { id: string; element?: string; attributes?: Record<string, string> } | null => {
    if (!node || typeof node !== 'object') return null;
    const item = node as { id?: string; element?: string; attributes?: Record<string, string>; children?: unknown[] };
    if (item.attributes?.[attr] === expected && item.id) return { id: item.id, element: item.element, attributes: item.attributes };
    for (const child of item.children ?? []) {
      const hit = findByAttr(child, attr, expected);
      if (hit) return hit;
    }
    return null;
  };

  const registration = registerHostReactView(views, 'com.example.workbench', () => React.createElement(HostWorkbenchFixture), '');
  let eventId = 1;
  try {
    await act(async () => {
      receive({ kind: 'host-ui.open', instanceId: 'wb-1' });
      await new Promise((resolve) => setTimeout(resolve, 25));
    });
    assert.ok(findByAttr(latestTree, 'class', 'nm-topbar'), 'initial header must exist');
    assert.ok(findByAttr(latestTree, 'class', 'nm-tabs'), 'initial nav must exist');

    for (const nextTab of ['health', 'processes', 'services', 'overview', 'processes'] as const) {
      const tabBtn = findByAttr(latestTree, 'data-tab-btn', nextTab);
      assert.ok(tabBtn, `tab button ${nextTab} must remain mounted`);
      await act(async () => {
        receive({ kind: 'host-ui.event', instanceId: 'wb-1', event: { eventId: eventId++, type: 'click', nodeId: tabBtn.id } });
        await new Promise((resolve) => setTimeout(resolve, 35));
      });
      assert.equal(staged.isFailed(), false, `tree must not fail on tab ${nextTab}`);
      assert.ok(findByAttr(latestTree, 'class', 'nm-topbar'), `header must survive switch to ${nextTab}`);
      assert.ok(findByAttr(latestTree, 'class', 'nm-tabs'), `nav must survive switch to ${nextTab}`);
      assert.ok(findByAttr(latestTree, 'data-tab', nextTab), `active content must be ${nextTab}`);
    }
    await act(async () => { receive({ kind: 'host-ui.close', instanceId: 'wb-1' }); });
  } finally {
    await act(async () => { registration.dispose(); });
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
    dom.window.close();
  }
});

test('hostDom omits unchanged css after sequence 1 when host advertises supportsOptionalCss', async () => {
  const dom = new JSDOM('<!doctype html><body></body>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLSelectElement', 'HTMLFormElement', 'Node', 'MutationObserver', 'Event', 'MouseEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });
  const { act, useState } = await import('react');
  const { registerHostReactView } = await import('./hostReact.js');
  let receive: (value: JsonValue) => void = () => {};
  const messages: Array<Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>> = [];
  const views = {
    onDidReceiveMessage(_id: string, listener: (value: JsonValue) => void) { receive = listener; return { dispose() {} }; },
    postMessage(_id: string, value: JsonValue) { messages.push(value as unknown as Extract<HostDrawnViewMessage, { kind: 'host-ui.update' }>); },
    getState: async () => undefined,
    setState: async () => {},
  };
  function Counter() {
    const [count, setCount] = useState(0);
    return <button onClick={() => setCount((v) => v + 1)}>Count {count}</button>;
  }
  const stylesheet = '.btn{display:flex}';
  const registration = registerHostReactView(views, 'com.example.optional-css', () => <Counter />, stylesheet);
  try {
    // 1. Host advertises supportsOptionalCss: css sent once on sequence 1, omitted afterwards.
    await act(async () => { receive({ kind: 'host-ui.open', instanceId: 'opt-1', supportsOptionalCss: true }); await new Promise((r) => setTimeout(r, 20)); });
    assert.equal(messages.length, 1);
    assert.equal(messages[0].css, stylesheet);
    const mountRoot = (messages[0].mutations[0] as unknown[])[2] as { children: Array<{ id: string }> };
    const buttonId = mountRoot.children[0].id;
    await act(async () => { receive({ kind: 'host-ui.event', instanceId: 'opt-1', event: { eventId: 1, type: 'click', nodeId: buttonId } }); await new Promise((r) => setTimeout(r, 20)); });
    assert.ok(messages.length >= 2);
    for (const subsequent of messages.slice(1)) {
      assert.equal(Object.hasOwn(subsequent, 'css'), false, 'subsequent updates must omit unchanged css when supportsOptionalCss is true');
    }
    await act(async () => { receive({ kind: 'host-ui.close', instanceId: 'opt-1' }); });

    // 2. Legacy host without supportsOptionalCss (or supportsOptionalCss: false): css continues to be included on every update.
    messages.length = 0;
    await act(async () => { receive({ kind: 'host-ui.open', instanceId: 'legacy-1', supportsOptionalCss: false }); await new Promise((r) => setTimeout(r, 20)); });
    assert.equal(messages[0].css, stylesheet);
    const legacyRoot = (messages[0].mutations[0] as unknown[])[2] as { children: Array<{ id: string }> };
    await act(async () => { receive({ kind: 'host-ui.event', instanceId: 'legacy-1', event: { eventId: 1, type: 'click', nodeId: legacyRoot.children[0].id } }); await new Promise((r) => setTimeout(r, 20)); });
    assert.ok(messages.length >= 2);
    assert.equal(messages.at(-1)!.css, stylesheet, 'legacy hosts without supportsOptionalCss must still receive css');
    await act(async () => { receive({ kind: 'host-ui.close', instanceId: 'legacy-1' }); });

    // 3. Empty initial render (null component) sends css on sequence 1 and omits it on subsequent render.
    messages.length = 0;
    let triggerShow: (() => void) | null = null;
    function Delayed() {
      const [shown, setShown] = useState(false);
      triggerShow = () => setShown(true);
      return shown ? <div>ready</div> : null;
    }
    const delayedReg = registerHostReactView(views, 'com.example.optional-css-empty', () => <Delayed />, stylesheet);
    try {
      await act(async () => { receive({ kind: 'host-ui.open', instanceId: 'empty-1', supportsOptionalCss: true }); await new Promise((r) => setTimeout(r, 20)); });
      assert.ok(messages.length >= 1);
      assert.equal(messages[0].css, stylesheet);
      const countBefore = messages.length;
      await act(async () => { triggerShow?.(); await new Promise((r) => setTimeout(r, 20)); });
      assert.ok(messages.length > countBefore);
      assert.equal(Object.hasOwn(messages.at(-1)!, 'css'), false);
      await act(async () => { receive({ kind: 'host-ui.close', instanceId: 'empty-1' }); });
    } finally {
      delayedReg.dispose();
    }
  } finally {
    registration.dispose();
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
    dom.window.close();
  }
});
