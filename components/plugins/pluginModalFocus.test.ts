import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { bindPluginModalFocus, registerPluginShadow } from './pluginModalFocus';

test('shell modality traps closed-shadow controls, Escape closes and restores trigger/inert state', () => {
  const dom = new JSDOM('<body><main><button id="trigger">New</button></main><div id="portal"><section role="dialog" aria-modal="true"><button id="close">Close</button><div id="surface"></div></section></div></body>', { pretendToBeVisual: true });
  const doc = dom.window.document;
  const shadow = doc.getElementById('surface')!.attachShadow({ mode: 'closed' });
  shadow.innerHTML = '<input><details><summary>Advanced</summary><input></details><button>Save</button>';
  const unregister = registerPluginShadow(doc.getElementById('surface')!, shadow);
  const trigger = doc.getElementById('trigger') as HTMLButtonElement; trigger.focus();
  let closed = 0;
  const cleanup = bindPluginModalFocus(doc.querySelector('section')!, doc.getElementById('portal')!, () => { closed++; });
  assert.equal(doc.querySelector('main')!.inert, true);
  assert.equal(doc.activeElement?.id, 'close');
  shadow.querySelector('button')!.focus();
  shadow.querySelector('button')!.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: 'Tab', bubbles: true, composed: true, cancelable: true }));
  assert.equal(doc.activeElement?.id, 'close');
  doc.getElementById('close')!.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: 'Tab', shiftKey: true, bubbles: true, cancelable: true }));
  assert.equal(shadow.activeElement, shadow.querySelector('button'));
  shadow.querySelector('input')!.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, composed: true, cancelable: true }));
  assert.equal(closed, 1);
  const security = doc.createElement('section'); security.setAttribute('role', 'dialog'); security.setAttribute('data-host-security-surface', ''); security.innerHTML = '<button>Allow</button>'; doc.body.append(security);
  return Promise.resolve().then(() => {
    assert.equal(doc.getElementById('portal')!.inert, true, 'trusted approval suspends plugin input');
    assert.equal(security.inert, false, 'approval must remain actionable');
    security.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    assert.equal(closed, 1, 'plugin Escape handler must yield to host approval');
    security.remove();
    return Promise.resolve();
  }).then(() => {
    assert.equal(doc.getElementById('portal')!.inert, false); assert.equal(doc.querySelector('main')!.inert, true);
  cleanup(); assert.equal(doc.querySelector('main')!.inert, false); assert.equal(doc.activeElement, trigger);
  unregister(); dom.window.close();
  });
});
