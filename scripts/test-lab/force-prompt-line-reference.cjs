// Invoked by the saved-local real PTY fixture using --prompt-on / --prompt-off.
const assert = require("node:assert/strict");

module.exports = async ({web, until, read, enabled}) => {
  const prompt = "demo@box:/fixture$";
  const buffer = () => read(`(() => { const b=window.activeXTerm.buffer.active; return Array.from({length:b.length},(_,i)=>b.getLine(i).translateToString(true));})()`);
  async function command(text) {
    await read("window.activeXTerm.focus()");
    await web.debugger.sendCommand("Input.insertText", {text});
    for (const type of ["keyDown","keyUp"]) {
      await web.debugger.sendCommand("Input.dispatchKeyEvent", {type,key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
    }
  }
  await command("PS1='demo@box:/fixture$ '");
  await until("bash prompt", async () => (await buffer()).some(line=>line===prompt));
  await command("printf 'LOWERCASE' | tr A-Z a-z");
  let lines = await until("unterminated output followed by a prompt", async () => {
    const rows = await buffer();
    const idx = rows.findIndex(line=>line.startsWith("lowercase"));
    return idx >= 0 && (rows[idx] === "lowercase"+prompt || rows[idx+1] === prompt) && rows.slice(idx,idx+2);
  });
  if (enabled) assert.deepEqual(lines, ["lowercase",prompt]);
  else assert.equal(lines[0], "lowercase"+prompt);
  console.log("Unterminated output with forcePromptNewLine =",enabled,JSON.stringify(lines));
  await command("printf '%s\\n' MIXED | tr A-Z a-z");
  lines = await until("newline-terminated output followed by one prompt", async () => {
    const rows=await buffer(), idx=rows.indexOf("mixed");
    return idx >= 0 && rows[idx+1] === prompt && rows.slice(idx,idx+2);
  });
  assert.deepEqual(lines, ["mixed",prompt]);
  console.log("Newline-terminated output",JSON.stringify(lines));
};
