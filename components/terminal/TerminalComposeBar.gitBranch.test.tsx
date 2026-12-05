import assert from 'node:assert/strict';
import test from 'node:test';
import React, { act } from 'react';
import { JSDOM } from 'jsdom';

test('Git deletion drafts wait for Enter and send only to the original terminal', async t => {
  const dom = new JSDOM('<div id="root"></div>', { pretendToBeVisual: true, url: 'http://localhost' });
  const win = dom.window;
  const globals = { window: win, document: win.document, localStorage: win.localStorage,
    Element: win.Element, HTMLElement: win.HTMLElement, Node: win.Node, NodeFilter: win.NodeFilter,
    CustomEvent: win.CustomEvent, MutationObserver: win.MutationObserver,
    getComputedStyle: win.getComputedStyle.bind(win), requestAnimationFrame: win.requestAnimationFrame.bind(win),
    cancelAnimationFrame: win.cancelAnimationFrame.bind(win), IS_REACT_ACT_ENVIRONMENT: true };
  const originals = Object.keys(globals).map(name => [name, Object.getOwnPropertyDescriptor(globalThis, name)] as const);
  for (const [name, value] of Object.entries(globals)) {
    Object.defineProperty(globalThis, name, { configurable: true, value });
  }
  // JSDOM has no layout. Supply a visible scroll viewport for the virtualizer.
  Object.defineProperties(win.HTMLElement.prototype, {
    offsetHeight: { get: () => 224 }, offsetWidth: { get: () => 360 },
    attachEvent: { value() {} }, detachEvent: { value() {} },
  });
  const { createRoot } = await import('react-dom/client');
  const { scopeGitBranchDraft } = await import('../../domain/terminalGitHead');
  const { I18nProvider } = await import('../../application/i18n/I18nProvider');
  const { TooltipProvider } = await import('../ui/tooltip');
  const { TerminalComposeBar } = await import('./TerminalComposeBar');
  const { createTerminalDirectoryController } = await import('../../application/state/terminalDirectoryController');
  const { registerTerminalDirectory } = await import('../../application/state/terminalDirectoryRegistry');
  const { terminalCwdStore } = await import('../../application/state/terminalCwdStore');
  const id = 'git-delete-draft';
  const head = { kind: 'branch', name: 'main', worktreeRoot: '/repo' } as const;
  let menuHead: { kind: 'branch'; name: string; worktreeRoot: string } = head;
  const opened: string[] = [];
  Object.defineProperty(win, 'netcatty', { value: {
    readLocalSessionGitHead: async () => head,
    listLocalSessionGitBranches: async () => ({ kind: 'branches', head: menuHead, branches: ['main', 'topic'] }),
    readLocalSessionGitChanges: async () => ({ kind: 'summary', files: 3, additions: 24, deletions: 7 }),
    readLocalSessionGitPullRequest: async () => ({ kind: 'pull-request', number: 42, draft: true, url: 'https://github.com/owner/repo/pull/42' }),
    openExternal: async (url: string) => { opened.push(url); },
  } });
  let ready = true;
  let liveCwd = '/repo';
  let pendingCwd: Promise<string> | undefined;
  const ptyWrites: string[] = [];
  const sent: string[] = [];
  const unregister = registerTerminalDirectory(id, createTerminalDirectoryController({
    sessionId: id, localPosixSessionId: 'local', isCurrent: () => true, isReady: () => ready,
    io: { cwd: async () => pendingCwd ?? liveCwd, list: async () => ({ entries: [], home: null }),
      realpath: async value => value, write: value => ptyWrites.push(value) },
    publish: cwd => terminalCwdStore.setCwd(id, cwd, 'backend-strict'),
  }));
  terminalCwdStore.setCwd(id, '/repo', 'osc7');
  const root = createRoot(win.document.querySelector('#root')!);
  t.after(async () => {
    await act(async () => root.unmount());
    unregister();
    terminalCwdStore.setCwd(id, null);
    win.close();
    for (const [name, descriptor] of originals) {
      if (descriptor) Object.defineProperty(globalThis, name, descriptor);
      else Reflect.deleteProperty(globalThis, name);
    }
  });
  const render = (sessionId: string) => <I18nProvider locale="en"><TooltipProvider><TerminalComposeBar
    sessionId={sessionId} composeSendToAll onClose={() => {}} onSend={text => { sent.push(text); }} />
  </TooltipProvider></I18nProvider>;
  await act(async () => root.render(render(id)));
  await act(async () => { await new Promise(resolve => setTimeout(resolve, 200)); });
  const changes = () => win.document.querySelector('[data-compose-git-changes]');
  for (let i = 0; (!changes()?.textContent?.includes('3 files') || !win.document.querySelector('button[data-compose-pull-request]')) && i < 100; i++) {
    await act(async () => { await new Promise(resolve => setTimeout(resolve, 10)); });
  }
  assert.equal(changes()?.textContent, '3 files \u00b7 +24 \u22127');
  assert.equal(changes()?.getAttribute('role'), 'group');
  const textarea = win.document.querySelector('textarea')!;
  textarea.value = 'keep this draft';
  textarea.setSelectionRange(5, 9);
  const pullRequest = () => win.document.querySelector<HTMLButtonElement>('button[data-compose-pull-request]');
  assert.equal(pullRequest()?.textContent, '#42 Draft');
  await act(async () => pullRequest()?.click());
  assert.deepEqual(opened, ['https://github.com/owner/repo/pull/42']);
  assert.equal(textarea.value, 'keep this draft');
  const stage = async (branch = 'topic', checkedOut = 'main') => {
    const chip = win.document.querySelector<HTMLButtonElement>('button[data-compose-git-branch]');
    assert.ok(chip);
    await act(async () => chip.click());
    const action = win.document.querySelector<HTMLButtonElement>(`[aria-label="Draft deletion of ${branch}"]`);
    assert.ok(action);
    assert.equal(win.document.querySelector(`[aria-label="Draft deletion of ${checkedOut}"]`), null);
    assert.equal(win.document.querySelector(`[role="gridcell"][title="${checkedOut}"]`)?.getAttribute('aria-selected'), 'true');
    await act(async () => {
      action.focus();
      action.click();
    });
    assert.equal(textarea.value, `git branch -d -- '${branch}'`);
    assert.equal(win.document.activeElement === textarea, true, 'focus goes to the draft as soon as the menu closes');
  };
  const press = (key: string, repeat = false) => act(async () => {
    win.document.activeElement?.dispatchEvent(new win.KeyboardEvent('keydown', { key, repeat, bubbles: true, cancelable: true }));
  });
  await stage();
  assert.deepEqual(ptyWrites, []);
  ready = false;
  await press('Enter');
  assert.deepEqual(ptyWrites, []);
  assert.match(win.document.querySelector('[role="status"]')?.textContent ?? '', /empty shell prompt/);
  await press('Escape');
  assert.equal(textarea.value, 'keep this draft');
  assert.deepEqual([textarea.selectionStart, textarea.selectionEnd], [5, 9]);

  ready = true;
  await stage();
  const draft = textarea.value;
  textarea.value = draft + '\necho extra';
  await press('Enter');
  assert.deepEqual(ptyWrites, []);
  const edited = draft.replace('-d', '-D');
  textarea.value = edited;
  await press('Enter');
  assert.deepEqual(ptyWrites, [scopeGitBranchDraft('/repo', edited) + '\r']);
  assert.deepEqual(sent, []);
  assert.equal(textarea.value, 'keep this draft');
  await press('Enter', true);
  assert.deepEqual(sent, []);

  await stage();
  let resolveCwd!: (path: string) => void;
  pendingCwd = new Promise(resolve => { resolveCwd = resolve; });
  await press('Enter');
  assert.equal(textarea.readOnly, true);
  await press('Escape');
  await act(async () => resolveCwd('/repo'));
  pendingCwd = undefined;
  assert.equal(ptyWrites.length, 1);
  assert.equal(textarea.value, 'keep this draft');

  // A separate process changed HEAD while the terminal was idle.
  menuHead = { ...head, name: 'topic' };
  await stage('main', 'topic');
  liveCwd = '/other';
  await press('Enter');
  assert.equal(ptyWrites.length, 1);
  assert.match(textarea.value, /branch -d/);
  await act(async () => root.render(render('different-session')));
  assert.equal(changes(), null);
  assert.equal(pullRequest(), null);
  assert.equal(textarea.value, 'keep this draft');
  assert.deepEqual(sent, []);
});
