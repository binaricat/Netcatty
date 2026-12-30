// Extra V1 reference workflow, run with replay.mjs --panels. Use the same
// validated remote events, mock clock and in-memory storage as the fleet.
import assert from 'node:assert/strict';

export async function replayPanels({
  t,
  nodes,
  text,
  button,
  hasClass,
  click,
  snapshot,
  advance,
  storage,
  context,
  record,
  input,
}) {
  const classNode = (name) => nodes().find((node) => hasClass(node, name));
  const active = () => text(classNode('nm-page-title'));
  const original = active();
  const check = (count, name, description) => {
    const panels = storage.get('monitor:panels');
    assert.equal(panels.length, count);
    assert.ok(panels.every((p) => p.hostIds.length === 0));
    const chosen = panels.find((p) => p.id === storage.get('monitor:activePanelId'));
    assert.equal(chosen.name, name);
    assert.equal(chosen.description, description);
    assert.equal(active(), name);
    assert.equal(text(classNode('nm-empty-title')), t('emptyPanelTitle'));
    assert.equal(classNode('nm-modal-card'), undefined);
    assert.equal(Object.hasOwn(button(t('deletePanel')).attributes, 'disabled'), count === 1);
    record('activePanel', { count, name, description });
  };
  const select = (name) =>
    click(
      name,
      nodes().find((node) => hasClass(node, 'nm-panel-item') && text(node.children[0]) === name),
    );
  const fields = async (before, after) => {
    const get = (i) => nodes().find((n) => n.attributes?.maxlength === ['120', '1000'][i]);
    for (let i = 0; i < 2; i++) {
      assert.equal(get(i).attributes.value, before[i]);
      await input(get(i).id, after[i]);
      assert.equal(get(i).attributes.value, after[i]);
    }
  };
  const first = ['Night shift', 'Empty fleet / 待添加'];
  const edited = ['New name', 'Testing edits / 已保存'];
  await click(t('newPanel'));
  assert.ok(Object.hasOwn(button(t('save')).attributes, 'disabled'));
  await fields(['', ''], ['  Night shift  ', first[1]]);
  await click(t('save'));
  check(2, ...first);
  await snapshot('panels-created', first[1]);
  await select(original);
  check(2, original, '');
  await select(first[0]);
  check(2, ...first);
  await click(t('editPanel'));
  await fields(first, ['Discarded', 'Not saved']);
  await click(t('cancel'));
  check(2, ...first);
  await click(t('editPanel'));
  await fields(first, edited);
  await snapshot('panels-editor', edited[0]);
  await click(t('save'));
  check(2, ...edited);
  // The original creates panel IDs from Date.now().
  await advance(1);
  await click(t('duplicatePanel'));
  check(3, edited[0] + ' Copy', edited[1]);
  await snapshot('panels-copy', edited[0] + ' Copy');
  const confirm = async (name, decision) => {
    let calls = 0;
    context.ui = {
      confirm: async (args) => {
        calls++;
        assert.equal(args.destructive, true);
        assert.equal(args.title, t('confirmDeletePanelTitle'));
        assert.ok(args.message.endsWith('(' + name + ')'));
        return decision;
      },
    };
    try {
      await click(t('deletePanel'));
      assert.equal(calls, 1);
      record('confirmDelete', { name, decision });
    } finally {
      delete context.ui;
    }
  };
  await confirm(edited[0] + ' Copy', true);
  check(2, original, '');
  await select(edited[0]);
  await confirm(edited[0], false);
  check(2, ...edited);
  await confirm(edited[0], true);
  check(1, original, '');
  await snapshot('panels-deleted', original);
}
