const assert = require("node:assert/strict");

module.exports = async ({main, until, xdo, press}) => {
  const history = "document.querySelector('[data-section=history-panel]')";
  const dialog = "document.querySelector('[role=dialog][data-state=open]')";
  const labelInput = `(${dialog})?.querySelector('#quick-add-snippet-label')`;
  const recorder = `(${dialog})?.querySelector('button[aria-pressed]')`;
  const button = (scope, name) => `[...(${scope}).querySelectorAll('button')].find(node =>
    [node.ariaLabel, node.title, node.textContent.trim()].includes(${JSON.stringify(name)}) &&
    node.getBoundingClientRect().width)`;
  const saveHistory = scope => `[...(${scope}).querySelectorAll('button[aria-label]')].find(node =>
    /save.*snippet/i.test(node.ariaLabel))`;
  const summary = () => main(`(${dialog})?.innerText || ''`);
  const waitForText = text => until(text, async () => (await summary()).includes(text));
  const key = chord => xdo("key", "--clearmodifiers", chord);

  await press(`[...document.querySelectorAll('button')].find(node =>
    (node.ariaLabel === 'History' || node.querySelector('svg.lucide-history')) &&
    node.getBoundingClientRect().width)`);
  await until("real command visible in remote History", () => main(`
    (${history})?.textContent.includes('printf history-capture-proof')`));
  await press(saveHistory(history));
  await until("QuickAdd editor", () => main(`!!(${labelInput})`));
  const bounds = await main(`(() => {
    const rect = (${dialog}).getBoundingClientRect();
    return [rect.width, rect.height, (${recorder}).getBoundingClientRect().height];
  })()`);
  assert.equal(bounds[0], 672);
  assert(bounds[1] <= 720 && bounds[2] === 40, bounds);
  console.log("Official History dialog and recorder size", bounds);

  await press(recorder);
  key("ctrl+j");
  await waitForText("This shortcut conflicts with Quick Switch");
  key("Escape");
  await waitForText("Click to set shortcut");
  await press(labelInput);
  xdo("type", "--clearmodifiers", "--", "Actual history shortcut");
  await press(recorder);
  key("ctrl+alt+9");
  await waitForText("Ctrl + Alt + 9");
  await press(button(dialog, "Save"));
  await until("editor closed after saving", () => main(`!(${dialog})`));

  const proof = await until("saved History command and shortcut", () => main(`
    JSON.parse(localStorage.getItem('netcatty_snippets_v1') || '[]')
      .find(snippet => snippet.label === 'Actual history shortcut')`));
  assert.equal(proof.shortkey, "Ctrl + Alt + 9");
  assert.equal(proof.command, "printf history-capture-proof");
  console.log("Saved from real SSH History", proof.command, proof.shortkey);

  await press(`[...(${history}).querySelectorAll('[role=button][aria-expanded]')].find(node =>
    node.innerText.includes('printf history-capture-proof'))`);
  const detail = `(${history})?.querySelector('[data-section=history-detail]')`;
  await until("expanded command detail", () => main(`!!(${detail})`));
  await press(saveHistory(detail));
  await until("detail editor", () => main(`!!(${labelInput})`));
  await press(recorder);
  key("ctrl+alt+9");
  await waitForText("This shortcut is already used by snippet: Actual history shortcut");
  await press(button(dialog, "Cancel"));
  await until("cancelled detail editor", () => main(`!(${dialog})`));
  console.log("Expanded History detail detected the newly saved shortcut");
};
